//! The small print: sheets full of words, one for each kind, faint to deep. A block shows whatever part of its sheet it covers.

use swash::scale::{Render, ScaleContext, Source};
use swash::zeno::{Format, Vector};
use swash::{FontRef, GlyphId};

use wgpu::TextureView;

use crate::Setting;
use crate::gpu::Gpu;
use crate::kinds::BARE;
use crate::space::chance;
use crate::things::Figure;

const SIDE: usize = 1024;
/// Smaller than this many screen points no letter is one any more.
const LEAST: f32 = 7.;
/// Between two words.
const SPACES: f32 = 2.;
/// How finely letters are placed between two screen points.
const SHARES: f32 = 4.;

/// The faces the print is set in, as the files hold them.
#[derive(Clone, Copy)]
pub struct Faces {
    pub sans: &'static [u8],
    pub mono: &'static [u8],
    pub korean: &'static [u8],
    pub korean_bold: &'static [u8],
}

/// What the figures are printed with, in the reader's language.
#[derive(Clone, Copy, Debug)]
pub struct Words {
    pub names: &'static [&'static str],
    pub talk: &'static [&'static str],
    pub loads: &'static [&'static str],
    pub code: &'static [&'static str],
}

/// How a kind is set: its size, whether it is bold, how far its lines are apart, and whether its letters are cut out of ink.
struct Set {
    size: f32,
    bold: bool,
    line: f32,
    cut_out: bool,
}

const fn set(size: f32, bold: bool, line: f32, cut_out: bool) -> Set {
    Set {
        size,
        bold,
        line,
        cut_out,
    }
}

const SETS: [Set; BARE as usize - 1] = [
    set(0.74, false, 1.55, false),
    set(0.80, false, 1.12, false),
    set(1., true, 0.98, false),
    set(1., true, 1.05, true),
    set(0.74, false, 1.45, true),
    set(0.92, true, 1.16, true),
];

struct Letter {
    ink: Vec<u8>,
    size: [usize; 2],
    from: [i32; 2],
}

/// One face at one size.
struct Hand<'a> {
    font: FontRef<'a>,
    size: f32,
    /// How much a face with no bold of its own is thickened.
    bolder: f32,
}

impl Hand<'_> {
    fn glyph(&self, letter: char) -> GlyphId {
        self.font.charmap().map(letter)
    }

    fn wide(&self, glyph: GlyphId) -> f32 {
        let metrics = self.font.glyph_metrics(&[]).scale(self.size);
        metrics.advance_width(glyph)
    }

    fn letter(&self, context: &mut ScaleContext, glyph: GlyphId, share: f32) -> Option<Letter> {
        let mut scaler = context.builder(self.font).size(self.size).build();
        let image = Render::new(&[Source::Outline])
            .format(Format::Alpha)
            .offset(Vector::new(share, 0.))
            .embolden(self.bolder)
            .render(&mut scaler, glyph)?;
        let at = image.placement;
        Some(Letter {
            ink: image.data,
            size: [at.width as usize, at.height as usize],
            from: [at.left, -at.top],
        })
    }
}

fn put(sheet: &mut [u8], letter: &Letter, [x, y]: [i32; 2]) {
    let wide = letter.size[0];
    for (row, inks) in letter.ink.chunks_exact(wide.max(1)).enumerate() {
        let y = y + letter.from[1] + row as i32;
        if !(0..SIDE as i32).contains(&y) {
            continue;
        }
        for (column, ink) in inks.iter().enumerate() {
            let x = x + letter.from[0] + column as i32;
            if (0..SIDE as i32).contains(&x) {
                let at = &mut sheet[y as usize * SIDE + x as usize];
                *at = (*at).max(*ink);
            }
        }
    }
}

/// Sets a sheet of `kind` in the words of a figure, `size` screen points high: how much ink there is at each point.
fn sheet(
    words: &[&str],
    kind: u8,
    size: f32,
    hands: [&'static [u8]; 2],
    own_bold: bool,
) -> Vec<u8> {
    let set = &SETS[usize::from(kind) - 1];
    let size = size * set.size;
    let hands = hands.map(|face| {
        let font = FontRef::from_index(face, 0)?;
        let thickened = set.bold && !own_bold;
        let bolder = if thickened { size / 24. } else { 0. };
        Some(Hand { font, size, bolder })
    });
    let mut ink = vec![0; SIDE * SIDE];
    let mut context = ScaleContext::new();
    let mut kept: Vec<((usize, GlyphId, u8), Option<Letter>)> = Vec::new();
    let line = size * set.line;
    let mut picked = 0;
    let mut pick = || {
        picked += 1;
        chance(picked, i32::from(kind))
    };
    let mut y = 0.;
    while y < SIDE as f32 + line {
        let base = (y + line / 2. + size * 0.36).round() as i32;
        let mut x = pick() * -80.;
        while x < SIDE as f32 {
            let word = words[(pick() * words.len() as f32) as usize % words.len()];
            for letter in word.chars() {
                let found = (hands.iter().enumerate()).find_map(|(i, hand)| {
                    let hand = hand.as_ref()?;
                    let glyph = hand.glyph(letter);
                    (glyph != 0).then_some((i, hand, glyph))
                });
                let Some((i, hand, glyph)) = found else {
                    continue;
                };
                let share = ((x - x.floor()) * SHARES) as u8;
                let key = (i, glyph, share);
                let at = kept.iter().position(|(own, _)| *own == key);
                let at = at.unwrap_or_else(|| {
                    let share = f32::from(share) / SHARES;
                    kept.push((key, hand.letter(&mut context, glyph, share)));
                    kept.len() - 1
                });
                if let (_, Some(letter)) = &kept[at] {
                    put(&mut ink, letter, [x.floor() as i32, base]);
                }
                x += hand.wide(glyph);
            }
            let space = hands.iter().flatten().next();
            x += space.map_or(size, |hand| hand.wide(hand.glyph(' ')) * SPACES);
        }
        y += line;
    }
    if set.cut_out {
        for ink in &mut ink {
            *ink = 255 - *ink;
        }
    }
    ink
}

/// Sets what these kinds of a figure are printed with, each kind a layer. A thing has the same ones all its life.
pub fn sheets(
    gpu: &Gpu,
    setting: &Setting,
    figure: Figure,
    kinds: impl Iterator<Item = u8>,
) -> TextureView {
    let Setting {
        room, faces, words, ..
    } = setting;
    let (words, size) = match figure {
        Figure::Roll | Figure::Pay => (words.names, 5.6),
        Figure::Pond => (words.talk, 5.6),
        Figure::Track => (words.loads, 6.0),
        Figure::Engine => (words.code, 5.2),
    };
    let own_bold = setting.korean && figure != Figure::Engine;
    let size = (size * room.scale).max(LEAST);
    let kinds: Vec<u8> = kinds.collect();
    let mut layers = Vec::with_capacity(SETS.len() * SIDE * SIDE);
    for (kind, set) in (1..BARE).zip(&SETS) {
        if !kinds.contains(&kind) {
            layers.resize(usize::from(kind) * SIDE * SIDE, 0);
            continue;
        }
        let korean = if set.bold {
            faces.korean_bold
        } else {
            faces.korean
        };
        let hands = match (figure, own_bold) {
            (Figure::Engine, _) => [faces.mono, korean],
            (_, true) => [korean, faces.sans],
            (_, false) => [faces.sans, korean],
        };
        layers.extend(sheet(words, kind, size, hands, own_bold));
    }
    gpu.grays("sheets", [SIDE as u32; 2], SETS.len() as u32, &layers)
}
