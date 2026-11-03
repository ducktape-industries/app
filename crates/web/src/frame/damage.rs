//! What a recycled frame buffer lacks of the page's newest frame, and the copy that brings it up
//! to date.

use super::Rect;

/// What one buffer lacks of the newest frame.
#[derive(Debug, PartialEq)]
pub(crate) enum Missing {
    /// All of it: a buffer never written, or one that missed as much as a whole frame.
    All,
    /// These rects of it, none inside another.
    Rects(Vec<Rect>),
}

impl Missing {
    pub(crate) fn add(&mut self, rect: Rect, frame: (i32, i32)) {
        let Missing::Rects(rects) = self else {
            return;
        };
        let Some(rect) = clamped(rect, frame) else {
            return;
        };
        let already_missed = rects.iter().any(|missed| contains(*missed, rect));
        if already_missed {
            return;
        }
        rects.retain(|missed| !contains(rect, *missed));
        rects.push(rect);
        let missed_area: i64 = rects.iter().copied().map(area).sum();
        if missed_area >= area((0, 0, frame.0, frame.1)) {
            *self = Missing::All;
        }
    }

    pub(crate) fn rects(self, (width, height): (i32, i32)) -> Vec<Rect> {
        match self {
            Missing::All => vec![(0, 0, width, height)],
            Missing::Rects(rects) => rects,
        }
    }
}

fn clamped((x, y, width, height): Rect, (frame_width, frame_height): (i32, i32)) -> Option<Rect> {
    let left = x.clamp(0, frame_width);
    let top = y.clamp(0, frame_height);
    let right = x.saturating_add(width).clamp(0, frame_width);
    let bottom = y.saturating_add(height).clamp(0, frame_height);
    let wide = right > left;
    let high = bottom > top;
    (wide & high).then_some((left, top, right - left, bottom - top))
}

fn contains(
    (x, y, width, height): Rect,
    (inner_x, inner_y, inner_width, inner_height): Rect,
) -> bool {
    let left = x <= inner_x;
    let top = y <= inner_y;
    let right = x + width >= inner_x + inner_width;
    let bottom = y + height >= inner_y + inner_height;
    left & top & right & bottom
}

fn area((_, _, width, height): Rect) -> i64 {
    i64::from(width) * i64::from(height)
}

/// Copies `rects` of a frame `frame_width` BGRA pixels wide into `to`, whose rows are `stride`
/// bytes apart.
pub(crate) fn copy(rects: &[Rect], from: &[u8], frame_width: i32, to: &mut [u8], stride: usize) {
    let from_stride = frame_width as usize * 4;
    for &(x, y, width, height) in rects {
        let (x, y, length) = (x as usize * 4, y as usize, width as usize * 4);
        for row in y..y + height as usize {
            let source = row * from_stride + x;
            let target = row * stride + x;
            to[target..target + length].copy_from_slice(&from[source..source + length]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: (i32, i32) = (10, 10);

    fn missing(rects: &[Rect]) -> Missing {
        let mut missing = Missing::Rects(Vec::new());
        for rect in rects {
            missing.add(*rect, FRAME);
        }
        missing
    }

    #[test]
    fn a_buffer_never_written_misses_the_whole_frame() {
        let mut missing = Missing::All;
        missing.add((1, 1, 2, 2), FRAME);
        assert_eq!(missing.rects(FRAME), vec![(0, 0, 10, 10)]);
    }

    #[test]
    fn a_rect_inside_one_already_missed_adds_nothing() {
        assert_eq!(
            missing(&[(0, 0, 4, 4), (1, 1, 2, 2)]),
            Missing::Rects(vec![(0, 0, 4, 4)])
        );
    }

    #[test]
    fn a_rect_holding_ones_already_missed_takes_their_place() {
        assert_eq!(
            missing(&[(1, 1, 2, 2), (5, 5, 1, 1), (0, 0, 4, 4)]),
            Missing::Rects(vec![(5, 5, 1, 1), (0, 0, 4, 4)]),
        );
    }

    #[test]
    fn rects_past_the_frame_are_cut_to_it() {
        assert_eq!(
            missing(&[(-2, 8, 5, 5), (20, 20, 1, 1)]),
            Missing::Rects(vec![(0, 8, 3, 2)])
        );
    }

    #[test]
    fn missing_a_whole_frame_of_rects_is_missing_all_of_it() {
        assert_eq!(missing(&[(0, 0, 10, 5), (0, 5, 10, 5)]), Missing::All);
    }

    #[test]
    fn copy_writes_only_the_rects_into_padded_rows() {
        let from: Vec<u8> = (0..24).collect();
        let mut to = vec![0xff; 32];
        copy(&[(1, 0, 2, 1)], &from, 3, &mut to, 16);
        assert_eq!(to[..4], [0xff; 4]);
        assert_eq!(to[4..12], from[4..12]);
        assert_eq!(to[12..], [0xff; 20]);
    }
}
