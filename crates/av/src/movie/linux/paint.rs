//! A decoded picture painted: its brightness and colours made blue, green, red and opaque by the film's own matrix and
//! range (the `yuv` crate's arithmetic), and turned the way up the file says it was taken.
use std::ops::Range;

use yuv::{YuvPlanarImage, YuvRange, YuvStandardMatrix, yuv420_to_bgra};

use crate::Picture;
use crate::codec::Yuv;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Matrix {
    /// The film does not say: BT.709 for a picture larger than a standard television's, else BT.601.
    #[default]
    Unsaid,
    Bt601,
    Bt709,
    Bt2020,
}

impl Matrix {
    /// The matrix an ISO 23091-2 `matrix_coefficients` names.
    pub(super) fn coded(number: u8) -> Self {
        match number {
            1 => Self::Bt709,
            5 | 6 => Self::Bt601,
            9 | 10 => Self::Bt2020,
            _ => Self::Unsaid,
        }
    }

    fn of(self, width: usize, height: usize) -> YuvStandardMatrix {
        match self {
            Self::Bt601 => YuvStandardMatrix::Bt601,
            Self::Bt709 => YuvStandardMatrix::Bt709,
            Self::Bt2020 => YuvStandardMatrix::Bt2020,
            Self::Unsaid => match width.max(height) > 1024 {
                true => YuvStandardMatrix::Bt709,
                false => YuvStandardMatrix::Bt601,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Colour {
    pub(super) matrix: Matrix,
    /// Brightness from 0 to 255, not from 16 to 235.
    pub(super) full: bool,
}

/// How a picture is turned upright: its rows made its columns, then either side mirrored.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Turn {
    pub(super) on_side: bool,
    pub(super) mirrored: bool,
    pub(super) flipped: bool,
}

impl Turn {
    /// The turn of a track header's matrix, whose `[a, b, c, d]` send a point to `ax + cy, bx + dy`.
    pub(super) fn of([a, b, c, d]: [i32; 4]) -> Self {
        let on_side = [a, d] == [0, 0] && [b, c] != [0, 0];
        let (across, down) = match on_side {
            true => (c, b),
            false => (a, d),
        };
        Self {
            on_side,
            mirrored: across < 0,
            flipped: down < 0,
        }
    }
}

/// How many rows are painted at a time of a picture on its side; an even number, as two rows share their colours.
const BAND: usize = 16;

/// Paints `rows` of the picture, which begin at an even one.
fn paint(yuv: &Yuv<'_>, colour: Colour, rows: Range<usize>, bgra: &mut [u8]) {
    let plane = |plane: usize, from: usize| &yuv.planes[plane][from * yuv.strides[plane]..];
    let part = YuvPlanarImage {
        y_plane: plane(0, rows.start),
        y_stride: yuv.strides[0] as u32,
        u_plane: plane(1, rows.start / 2),
        u_stride: yuv.strides[1] as u32,
        v_plane: plane(2, rows.start / 2),
        v_stride: yuv.strides[2] as u32,
        width: yuv.width as u32,
        height: rows.len() as u32,
    };
    let range = match colour.full {
        true => YuvRange::Full,
        false => YuvRange::Limited,
    };
    let matrix = colour.matrix.of(yuv.width, yuv.height);
    yuv420_to_bgra(&part, bgra, part.width * 4, range, matrix)
        .expect("a decoder's planes hold its picture");
}

pub(super) fn painted(yuv: &Yuv<'_>, colour: Colour, turn: Turn) -> Picture {
    let (width, height) = (yuv.width, yuv.height);
    let mut bgra = vec![0; width * height * 4];
    if turn.on_side {
        let mut band = vec![0; width * 4 * BAND];
        for top in (0..height).step_by(BAND) {
            let rows = top..height.min(top + BAND);
            paint(yuv, colour, rows.clone(), &mut band);
            for (x, out) in bgra.chunks_exact_mut(height * 4).enumerate() {
                let from = if turn.flipped { width - 1 - x } else { x };
                for (y, row) in rows.clone().zip(band.chunks_exact(width * 4)) {
                    let to = if turn.mirrored { height - 1 - y } else { y };
                    out[to * 4..][..4].copy_from_slice(&row[from * 4..][..4]);
                }
            }
        }
        return picture(height, width, bgra);
    }
    paint(yuv, colour, 0..height, &mut bgra);
    if turn.flipped {
        let (top, bottom) = bgra.split_at_mut(height / 2 * width * 4);
        let bottom = bottom.rchunks_exact_mut(width * 4);
        (top.chunks_exact_mut(width * 4).zip(bottom)).for_each(|(a, b)| a.swap_with_slice(b));
    }
    if turn.mirrored {
        bgra.chunks_exact_mut(width * 4)
            .for_each(|row| row.as_chunks_mut::<4>().0.reverse());
    }
    picture(width, height, bgra)
}

fn picture(width: usize, height: usize, bgra: Vec<u8>) -> Picture {
    Picture {
        width: width as u32,
        height: height as u32,
        bgra,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(colour: Colour, light: u8, u: u8, v: u8) -> [u8; 4] {
        let (light, u, v) = ([light; 4], [u], [v]);
        let yuv = Yuv {
            width: 2,
            height: 2,
            planes: [&light, &u, &v],
            strides: [2, 1, 1],
        };
        let painted = painted(&yuv, colour, Turn::default());
        painted.bgra[..4].try_into().unwrap()
    }

    fn close(one: [u8; 4], other: [u8; 4]) -> bool {
        let mut apart = one
            .iter()
            .zip(other)
            .map(|(one, other)| one.abs_diff(other));
        apart.all(|apart| apart <= 1)
    }

    #[test]
    fn a_colour_is_painted_by_the_films_own_matrix_and_range() {
        let of = |matrix, full| Colour { matrix, full };
        let hd = of(Matrix::Bt709, false);
        assert_eq!(flat(hd, 16, 128, 128), [0, 0, 0, 255]);
        assert_eq!(flat(hd, 235, 128, 128), [255, 255, 255, 255]);
        assert!(close(flat(hd, 63, 102, 240), [0, 0, 255, 255]), "red");
        let sd = of(Matrix::Bt601, false);
        assert!(close(flat(sd, 81, 90, 240), [0, 0, 255, 255]), "red");
        assert!(close(flat(sd, 41, 240, 110), [255, 0, 0, 255]), "blue");
        assert_eq!(
            flat(of(Matrix::Bt601, true), 16, 128, 128),
            [16, 16, 16, 255]
        );
        assert_eq!(
            flat(Colour::default(), 81, 90, 240),
            flat(sd, 81, 90, 240),
            "a small picture that does not say is a standard television's"
        );
    }

    #[test]
    fn a_picture_is_turned_the_way_up_its_header_says() {
        let light = [10, 20, 30, 40, 50, 60];
        let yuv = Yuv {
            width: 3,
            height: 2,
            planes: [&light, &[128; 2], &[128; 2]],
            strides: [3, 2, 2],
        };
        let one = 1 << 16;
        let turned = |matrix| {
            let colour = Colour {
                matrix: Matrix::Bt601,
                full: true,
            };
            let painted = painted(&yuv, colour, Turn::of(matrix));
            let light: Vec<u8> = painted.bgra.iter().step_by(4).copied().collect();
            (painted.width, light)
        };
        assert_eq!(turned([one, 0, 0, one]), (3, vec![10, 20, 30, 40, 50, 60]));
        assert_eq!(turned([0, one, -one, 0]), (2, vec![40, 10, 50, 20, 60, 30]));
        assert_eq!(
            turned([-one, 0, 0, -one]),
            (3, vec![60, 50, 40, 30, 20, 10])
        );
        assert_eq!(turned([0, -one, one, 0]), (2, vec![30, 60, 20, 50, 10, 40]));
        assert_eq!(turned([-one, 0, 0, one]), (3, vec![30, 20, 10, 60, 50, 40]));
        assert_eq!(turned([0; 4]), (3, vec![10, 20, 30, 40, 50, 60]));
    }
}
