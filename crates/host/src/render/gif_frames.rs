//! The frames of a GIF one after another, round after round, each decoded as it is asked for and
//! made as small as the box it is drawn in. A frame is what the ones before it left, so to go back is to
//! decode the round anew up to there.
use super::picture_resources::{RasterFit, bgra, rgba_bytes, rgba_fits};
use gif::DisposalMethod;
use gpui_kit::{FrameTimes, MovingFrames};
use image::RgbaImage;
use image::imageops::{crop_imm, overlay, replace};
use std::io::Cursor;
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

type Decoder = gif::Decoder<Cursor<Arc<[u8]>>>;

fn at_its_start(file: &Arc<[u8]>) -> Option<Decoder> {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::RGBA);
    options.read_info(Cursor::new(file.clone())).ok()
}

/// When each frame of the round shows, read without decoding one.
fn frame_times(file: &Arc<[u8]>) -> Option<FrameTimes> {
    let mut options = gif::DecodeOptions::new();
    options.skip_frame_decoding(true);
    let mut decoder = options.read_info(Cursor::new(file.clone())).ok()?;
    let delays = std::iter::from_fn(|| {
        let frame = decoder.next_frame_info().ok()??;
        Some(Duration::from(played_delay(frame.delay)))
    });
    Some(FrameTimes::of(delays))
}

pub(super) struct GifFrames {
    file: Arc<[u8]>,
    decoder: Decoder,
    canvas: RgbaImage,
    changed: Area,
    smaller: Option<Smaller>,
    budget: u64,
    times: FrameTimes,
    /// Which frame of the round comes next, counted from 0.
    next: usize,
}

impl GifFrames {
    pub(super) fn new(bytes: &[u8], fit: Option<RasterFit>, budget: u64) -> Option<Self> {
        let file: Arc<[u8]> = bytes.into();
        let decoder = at_its_start(&file)?;
        let own = (u32::from(decoder.width()), u32::from(decoder.height()));
        let held_beside_frames = file.len() as u64 + rgba_bytes(own.0, own.1);
        let room = budget.checked_sub(held_beside_frames)?;
        let asked = fit.map_or(own, |fit| fit.decoded_sides(own));
        let sides = sides_within(asked, room / 3)?;
        let canvas = RgbaImage::new(own.0, own.1);
        Some(Self {
            times: frame_times(&file)?,
            smaller: (sides != own).then(|| Smaller::of(&canvas, sides)),
            changed: Area::default(),
            canvas,
            file,
            decoder,
            budget,
            next: 0,
        })
    }

    pub(super) fn held_beside_frames(&self) -> usize {
        let smaller = self.smaller.as_ref();
        let smaller = smaller.map_or(0, |smaller| smaller.drawn.as_raw().len());
        self.file.len() + self.canvas.as_raw().len() + smaller
    }

    fn drawn(&mut self, area: &Area) -> RgbaImage {
        let changed = std::mem::take(&mut self.changed);
        let Some(smaller) = &mut self.smaller else {
            return self.canvas.clone();
        };
        smaller.draw(&self.canvas, &changed);
        smaller.draw(&self.canvas, area);
        smaller.drawn.clone()
    }

    fn whole(&self) -> Area {
        Area::of(&self.canvas, (0, 0), self.canvas.dimensions())
    }

    /// Puts the next frame of the round on the canvas, where `shown` finds it, and takes off again what
    /// the one after it is not to find there.
    fn puts<R>(&mut self, shown: impl FnOnce(&mut Self, &Area) -> R) -> Option<(R, image::Delay)> {
        let frame = self.decoder.next_frame_info().ok()??;
        let (width, height) = (u32::from(frame.width), u32::from(frame.height));
        let (left, top) = (u32::from(frame.left), u32::from(frame.top));
        let (dispose, delay) = (frame.dispose, played_delay(frame.delay));
        if !rgba_fits(width, height, self.budget) {
            return None;
        }
        let mut pixels = RgbaImage::new(width, height);
        self.decoder.read_into_buffer(&mut pixels).ok()?;
        let pixels = bgra(pixels);
        let area = Area::of(&self.canvas, (left, top), (width, height));
        let goes_back_to = match dispose {
            DisposalMethod::Any | DisposalMethod::Keep => None,
            DisposalMethod::Background => Some(RgbaImage::new(width, height)),
            DisposalMethod::Previous => {
                Some(crop_imm(&self.canvas, left, top, width, height).to_image())
            }
        };
        overlay(&mut self.canvas, &pixels, left.into(), top.into());
        let shown = shown(self, &area);
        if let Some(before) = goes_back_to {
            replace(&mut self.canvas, &before, left.into(), top.into());
            self.changed = area;
        }
        self.next += 1;
        Some((shown, delay))
    }

    fn next_in_round(&mut self) -> Option<(Duration, image::Frame)> {
        let begins = self.times.begins(self.next)?;
        let (shown, delay) = self.puts(Self::drawn)?;
        Some((begins, image::Frame::from_parts(shown, 0, 0, delay)))
    }

    fn starts_over(&mut self) -> Option<()> {
        self.decoder = at_its_start(&self.file)?;
        self.canvas.fill(0);
        self.changed = self.whole();
        self.next = 0;
        Some(())
    }
}

impl MovingFrames for GifFrames {
    fn lasts(&self) -> Duration {
        self.times.lasts()
    }

    fn next(&mut self) -> Option<(Duration, image::Frame)> {
        if let Some(frame) = self.next_in_round() {
            return Some(frame);
        }
        let moves = self.next > 1;
        self.times = std::mem::take(&mut self.times).first(self.next);
        if !moves {
            return None;
        }
        self.starts_over()?;
        self.next_in_round()
    }

    fn go_to(&mut self, at: Duration) {
        let there = self.times.showing(at);
        if there < self.next && self.starts_over().is_none() {
            return;
        }
        while self.next < there {
            if self.puts(|_, _| ()).is_none() {
                break;
            }
        }
        self.changed = self.whole();
    }
}

/// Pixels of a canvas, by their columns and their rows.
#[derive(Default)]
struct Area {
    across: Range<u32>,
    down: Range<u32>,
}

impl Area {
    fn of(canvas: &RgbaImage, (left, top): (u32, u32), (width, height): (u32, u32)) -> Self {
        let (right, bottom) = canvas.dimensions();
        Self {
            across: left.min(right)..(left + width).min(right),
            down: top.min(bottom)..(top + height).min(bottom),
        }
    }
}

/// The pixels one of a smaller picture covers on one side, each with its share of them.
type Covered = Vec<(usize, f32)>;

/// A canvas made smaller, each pixel the mean of those it covers.
struct Smaller {
    drawn: RgbaImage,
    across: Vec<Covered>,
    down: Vec<Covered>,
}

impl Smaller {
    fn of(canvas: &RgbaImage, (width, height): (u32, u32)) -> Self {
        let mut smaller = Self {
            drawn: RgbaImage::new(width, height),
            across: (0..width)
                .map(|pixel| covered(pixel, width, canvas.width()))
                .collect(),
            down: (0..height)
                .map(|pixel| covered(pixel, height, canvas.height()))
                .collect(),
        };
        let whole = Area::of(canvas, (0, 0), canvas.dimensions());
        smaller.draw(canvas, &whole);
        smaller
    }

    fn draw(&mut self, canvas: &RgbaImage, area: &Area) {
        let (width, height) = self.drawn.dimensions();
        let columns = covering(&area.across, width, canvas.width());
        let rows = covering(&area.down, height, canvas.height());
        let line = canvas.width() as usize * 4;
        let mut sums = vec![0f32; line];
        for row in rows {
            sums.fill(0.);
            for (y, share) in &self.down[row] {
                let pixels = &canvas.as_raw()[y * line..][..line];
                for (sum, part) in sums.iter_mut().zip(pixels) {
                    *sum += f32::from(*part) * share;
                }
            }
            for column in columns.clone() {
                let mut mean = [0.5; 4];
                for (x, share) in &self.across[column] {
                    for (sum, part) in mean.iter_mut().zip(&sums[x * 4..][..4]) {
                        *sum += part * share;
                    }
                }
                let pixel = self.drawn.get_pixel_mut(column as u32, row as u32);
                pixel.0 = mean.map(|part| part as u8);
            }
        }
    }
}

fn covered(pixel: u32, pixels: u32, canvas: u32) -> Covered {
    let [pixel, pixels, canvas] = [pixel, pixels, canvas].map(u64::from);
    let (from, to) = (pixel * canvas, (pixel + 1) * canvas);
    let share = |under: u64| {
        let within = to.min((under + 1) * pixels) - from.max(under * pixels);
        (under as usize, within as f32 / canvas as f32)
    };
    (from / pixels..to.div_ceil(pixels)).map(share).collect()
}

fn covering(area: &Range<u32>, pixels: u32, canvas: u32) -> Range<usize> {
    let [from, to, pixels, canvas] = [area.start, area.end, pixels, canvas].map(u64::from);
    (from * pixels / canvas) as usize..(to * pixels).div_ceil(canvas) as usize
}

fn sides_within((width, height): (u32, u32), most_bytes: u64) -> Option<(u32, u32)> {
    let asked = rgba_bytes(width, height);
    let scale = (most_bytes as f64 / asked as f64).sqrt().min(1.);
    let side = |length: u32| ((f64::from(length) * scale) as u32).max(1);
    let sides = (side(width), side(height));
    let has_pixels = asked > 0;
    (has_pixels & rgba_fits(sides.0, sides.1, most_bytes)).then_some(sides)
}

fn played_delay(hundredths: u16) -> image::Delay {
    let played = match hundredths {
        0 | 1 => 10,
        longer => u32::from(longer),
    };
    image::Delay::from_numer_denom_ms(played * 10, 1)
}

#[cfg(test)]
mod tests {
    use super::super::picture_resources::inside;
    use super::*;
    use image::AnimationDecoder as _;

    const AMPLE: u64 = 64 << 20;
    const PALETTE: [u8; 12] = [0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255];

    fn frame_with_every_third_pixel_clear(
        shade: u8,
        at: (u16, u16),
        sides: (u16, u16),
    ) -> gif::Frame<'static> {
        let pixels = usize::from(sides.0) * usize::from(sides.1);
        let shades = (0..pixels).map(|pixel| if pixel % 3 == 0 { 0 } else { shade });
        gif::Frame {
            left: at.0,
            top: at.1,
            width: sides.0,
            height: sides.1,
            buffer: shades.collect::<Vec<_>>().into(),
            transparent: Some(0),
            delay: 7,
            ..gif::Frame::default()
        }
    }

    fn file(frames: impl IntoIterator<Item = gif::Frame<'static>>) -> Vec<u8> {
        let mut encoder = gif::Encoder::new(Vec::new(), 8, 6, &PALETTE).unwrap();
        for frame in frames {
            encoder.write_frame(&frame).unwrap();
        }
        encoder.into_inner().unwrap()
    }

    fn parts(disposes: [DisposalMethod; 2]) -> [gif::Frame<'static>; 3] {
        let [first, second] = disposes;
        [
            gif::Frame {
                dispose: first,
                ..frame_with_every_third_pixel_clear(1, (0, 0), (8, 6))
            },
            gif::Frame {
                dispose: second,
                ..frame_with_every_third_pixel_clear(2, (2, 1), (4, 3))
            },
            frame_with_every_third_pixel_clear(3, (5, 2), (3, 4)),
        ]
    }

    fn as_the_image_crate_reads_it(file: &[u8]) -> Vec<RgbaImage> {
        let decoder = image::codecs::gif::GifDecoder::new(Cursor::new(file)).unwrap();
        let frames = decoder.into_frames().map(|frame| frame.unwrap());
        frames.map(|frame| bgra(frame.into_buffer())).collect()
    }

    fn one_after_another(mut frames: GifFrames) -> impl Iterator<Item = image::Frame> {
        std::iter::from_fn(move || frames.next().map(|(_, frame)| frame))
    }

    fn played(file: &[u8], fit: Option<RasterFit>, frames: usize) -> Vec<RgbaImage> {
        let played = one_after_another(GifFrames::new(file, fit, AMPLE).unwrap());
        let played = played.take(frames);
        played.map(image::Frame::into_buffer).collect()
    }

    #[test]
    fn each_round_shows_the_frames_the_format_says() {
        for first in [
            DisposalMethod::Any,
            DisposalMethod::Keep,
            DisposalMethod::Background,
            DisposalMethod::Previous,
        ] {
            for second in [DisposalMethod::Keep, DisposalMethod::Background] {
                let file = file(parts([first, second]));
                let whole = as_the_image_crate_reads_it(&file);
                let two_rounds = [&whole[..], &whole].concat();
                assert_eq!(played(&file, None, 6), two_rounds, "{first:?}");
                let smaller = two_rounds
                    .iter()
                    .map(|frame| Smaller::of(frame, (5, 4)).drawn);
                assert_eq!(
                    played(&file, Some(inside(5)), 6),
                    smaller.collect::<Vec<_>>(),
                    "{first:?}, made smaller"
                );
            }
        }
    }

    #[test]
    fn a_frame_past_the_edge_of_the_picture_draws_what_is_within() {
        let past = file([
            frame_with_every_third_pixel_clear(1, (0, 0), (8, 6)),
            frame_with_every_third_pixel_clear(2, (6, 4), (8, 6)),
        ]);
        let [first, second] = &played(&past, None, 2)[..] else {
            panic!("two frames");
        };
        let changed = (second.enumerate_pixels())
            .filter(|(x, y, pixel)| *pixel != first.get_pixel(*x, *y))
            .map(|(x, y, _)| (x, y));
        assert_eq!(changed.collect::<Vec<_>>(), [(7, 4), (6, 5)]);
    }

    #[test]
    fn a_frame_plays_for_its_delay_and_one_of_a_hundredth_or_none_for_a_tenth() {
        for (told, played) in [(0, 100), (1, 100), (2, 20), (7, 70), (u16::MAX, 655_350)] {
            let frames = [1, 2].map(|shade| gif::Frame {
                delay: told,
                ..frame_with_every_third_pixel_clear(shade, (0, 0), (8, 6))
            });
            let mut frames = GifFrames::new(&file(frames), None, AMPLE).unwrap();
            let (_, frame) = frames.next().unwrap();
            let delay = frame.delay();
            assert_eq!(delay, image::Delay::from_numer_denom_ms(played, 1));
        }
    }

    #[test]
    fn a_gif_of_one_frame_ends_and_one_broken_off_plays_what_it_has() {
        let one = file([frame_with_every_third_pixel_clear(1, (0, 0), (8, 6))]);
        let frames = GifFrames::new(&one, None, AMPLE).unwrap();
        assert_eq!(one_after_another(frames).count(), 1);

        let mut broken = file(parts([DisposalMethod::Keep; 2]));
        let whole = as_the_image_crate_reads_it(&broken);
        broken.truncate(broken.len() - 8);
        let two_rounds = [&whole[..2], &whole[..2]].concat();
        assert_eq!(played(&broken, None, 4), two_rounds);
    }

    #[test]
    fn sent_anywhere_in_its_round_it_shows_the_frame_of_that_moment_and_goes_on_from_it() {
        let file = file(parts([
            DisposalMethod::Previous,
            DisposalMethod::Background,
        ]));
        for fit in [None, Some(inside(5))] {
            let round = played(&file, fit, 3);
            let mut frames = GifFrames::new(&file, fit, AMPLE).unwrap();
            assert_eq!(frames.lasts(), Duration::from_millis(210));
            for (at_ms, there) in [(140, 2), (0, 0), (139, 1), (70, 1), (210, 2), (69, 0)] {
                frames.go_to(Duration::from_millis(at_ms));
                for (after, begins_ms) in [(0, 70 * there), (1, 70 * ((there + 1) % 3))] {
                    let (begins, frame) = frames.next().unwrap();
                    assert_eq!(begins, Duration::from_millis(begins_ms as u64), "{at_ms}");
                    let shown = &round[(there + after) % 3];
                    assert_eq!(frame.into_buffer(), *shown, "{at_ms}, {after} after it");
                }
            }
        }
    }

    #[test]
    fn a_round_broken_off_lasts_as_long_as_what_it_shows() {
        let mut broken = file(parts([DisposalMethod::Keep; 2]));
        broken.truncate(broken.len() - 8);
        let mut frames = GifFrames::new(&broken, None, AMPLE).unwrap();
        let begun: Vec<_> = (0..3).map(|_| frames.next().unwrap().0).collect();
        assert_eq!(begun, [0, 70, 0].map(Duration::from_millis));
        assert_eq!(frames.lasts(), Duration::from_millis(140));
    }

    #[test]
    fn a_smaller_frame_is_the_mean_of_the_pixels_each_of_its_own_covers() {
        let shades = [0, 90, 180, 252, 252, 252];
        let canvas = RgbaImage::from_fn(3, 2, |x, y| {
            image::Rgba([shades[(y * 3 + x) as usize], 0, 0, 255])
        });
        let drawn = |sides| {
            let pixels = Smaller::of(&canvas, sides).drawn;
            pixels.pixels().map(|pixel| pixel.0).collect::<Vec<_>>()
        };
        assert_eq!(
            drawn((2, 2)),
            [30, 150, 252, 252].map(|red| [red, 0, 0, 255])
        );
        assert_eq!(drawn((1, 1)), [[171, 0, 0, 255]]);
    }

    #[test]
    fn its_frames_shrink_to_the_room_its_file_and_canvas_leave() {
        let file = file([
            frame_with_every_third_pixel_clear(1, (0, 0), (8, 6)),
            frame_with_every_third_pixel_clear(2, (0, 0), (8, 6)),
        ]);
        let beside = file.len() as u64 + 8 * 6 * 4;
        let sides = |budget| {
            let mut frames = GifFrames::new(&file, None, budget)?;
            let (_, frame) = frames.next().unwrap();
            Some(frame.into_buffer().dimensions())
        };
        assert_eq!(sides(beside + 3 * 8 * 6 * 4), Some((8, 6)));
        assert_eq!(sides(beside + 3 * 4 * 3 * 4), Some((4, 3)));
        assert_eq!(sides(beside + 11), None, "not three pixels left");
        assert_eq!(sides(beside - 1), None, "no canvas");
    }
}
