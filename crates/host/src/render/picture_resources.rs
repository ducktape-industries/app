//! Decoding a view's raster into a gpui `RenderImage`, and the bound the
//! picture caches in pictures.rs share: the device's picture memory setting
//! (`backend::memory_bounds`), which also bounds what one decode allocates.
use super::*;
use image::{AnimationDecoder, ImageDecoder};

const ENTRY_BYTES: usize = std::mem::size_of::<(u64, (Arc<RenderImage>, u64))>();

fn picture_bytes() -> u64 {
    crate::backend::memory_bounds().picture_bytes
}

fn rgba_fits(width: u32, height: u32, budget: u64) -> bool {
    (u64::from(width) * u64::from(height)).saturating_mul(4) <= budget
}

pub(super) fn cache_fits(count: usize, used: usize, additional: usize, budget: u64) -> bool {
    let charged = (count.saturating_add(1))
        .saturating_mul(ENTRY_BYTES)
        .saturating_add(used)
        .saturating_add(additional);
    charged as u64 <= budget
}

pub(super) fn decode_image(data: &wire::ImageData) -> Option<RenderImage> {
    let frames = match data {
        wire::ImageData::Resource(_) | wire::ImageData::Refusal(_) | wire::ImageData::Blobs(_) => {
            return None;
        }
        wire::ImageData::Rgba {
            width,
            height,
            pixels,
        } => vec![image::Frame::new(image::RgbaImage::from_raw(
            *width,
            *height,
            pixels.clone(),
        )?)],
        wire::ImageData::Encoded(bytes) => encoded(bytes, None)?,
    };
    Some(rendered(frames))
}

fn encoded(bytes: &[u8], fit: Option<RasterFit>) -> Option<Vec<image::Frame>> {
    let budget = picture_bytes();
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::no_limits();
    limits.max_alloc = Some(budget);
    if reader.format() == Some(image::ImageFormat::Gif) {
        return animated(bytes, limits, budget, fit);
    }
    reader.limits(limits);
    let decoder = reader.into_decoder().ok()?;
    let (width, height) = decoder.dimensions();
    if !rgba_fits(width, height, budget) {
        return None;
    }
    let pixels = image::DynamicImage::from_decoder(decoder)
        .ok()?
        .into_rgba8();
    Some(vec![image::Frame::new(fitted(pixels, fit))])
}

fn animated(
    bytes: &[u8],
    limits: image::Limits,
    budget: u64,
    fit: Option<RasterFit>,
) -> Option<Vec<image::Frame>> {
    let mut decoder = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes)).ok()?;
    decoder.set_limits(limits).ok()?;
    let (width, height) = decoder.dimensions();
    if !rgba_fits(width, height, budget) {
        return None;
    }
    let mut frames = Vec::new();
    let mut held_bytes = 0u64;
    for frame in decoder.into_frames() {
        let Ok(frame) = frame else {
            break;
        };
        let delay = played_delay(frame.delay());
        let pixels = fitted(frame.into_buffer(), fit);
        held_bytes = held_bytes.saturating_add(pixels.as_raw().len() as u64);
        if held_bytes > budget {
            frames.truncate(1);
            break;
        }
        frames.push(image::Frame::from_parts(pixels, 0, 0, delay));
    }
    (!frames.is_empty()).then_some(frames)
}

fn played_delay(delay: image::Delay) -> image::Delay {
    let (numerator, denominator) = delay.numer_denom_ms();
    let at_most_ten_milliseconds = u64::from(numerator) <= 10 * u64::from(denominator);
    match at_most_ten_milliseconds {
        true => image::Delay::from_numer_denom_ms(100, 1),
        false => delay,
    }
}

fn rendered(frames: Vec<image::Frame>) -> RenderImage {
    let frames: Vec<image::Frame> = frames
        .into_iter()
        .map(|frame| {
            let (left, top, delay) = (frame.left(), frame.top(), frame.delay());
            let mut pixels = frame.into_buffer();
            for pixel in pixels.pixels_mut() {
                pixel.0.swap(0, 2);
            }
            image::Frame::from_parts(pixels, left, top, delay)
        })
        .collect();
    RenderImage::new(frames)
}

/// How a blob picture is decoded, by its object fit, and the device-pixel bound it is decoded within.
#[derive(Clone, Copy)]
pub(super) enum RasterFit {
    /// Contain and ScaleDown: fitted inside the drawn box, each side rounded up to a power of two.
    Inside((u32, u32)),
    /// Cover and Fill: covering the drawn box, each side rounded up to a power of two.
    Covering((u32, u32)),
    /// None, drawn at the raster's own size: fitted inside the window, read once per picture.
    Window((u32, u32)),
}

pub(super) fn raster_fit(
    style: &gpui_kit::StyleRefinement,
    fit: wire::ImageObjectFit,
    window: &Window,
) -> RasterFit {
    let viewport = window.viewport_size();
    let scale = window.scale_factor();
    let drawn = |length: Option<gpui_kit::Length>, whole: Pixels| match length {
        Some(gpui_kit::Length::Definite(gpui_kit::DefiniteLength::Absolute(absolute))) => {
            absolute.to_pixels(window.rem_size()).min(whole)
        }
        _ => whole,
    };
    let device_bucket = |length: Pixels| {
        let device = (f32::from(length) * scale).ceil().max(1.) as u32;
        device.checked_next_power_of_two().unwrap_or(u32::MAX)
    };
    let drawn_box = (
        device_bucket(drawn(style.size.width, viewport.width)),
        device_bucket(drawn(style.size.height, viewport.height)),
    );
    match fit {
        wire::ImageObjectFit::Contain | wire::ImageObjectFit::ScaleDown => {
            RasterFit::Inside(drawn_box)
        }
        wire::ImageObjectFit::Cover | wire::ImageObjectFit::Fill => RasterFit::Covering(drawn_box),
        wire::ImageObjectFit::None => RasterFit::Window((
            (f32::from(viewport.width) * scale) as u32,
            (f32::from(viewport.height) * scale) as u32,
        )),
    }
}

pub(super) fn raster_key(hash: u64, fit: RasterFit) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::hash::DefaultHasher::new();
    match fit {
        RasterFit::Inside(within) => (hash, 0u8, within).hash(&mut hasher),
        RasterFit::Covering(within) => (hash, 1u8, within).hash(&mut hasher),
        RasterFit::Window(_) => return hash,
    }
    hasher.finish()
}

pub(super) fn decode_fitted(bytes: &[u8], fit: RasterFit) -> Option<RenderImage> {
    encoded(bytes, Some(fit)).map(rendered)
}

fn fitted(pixels: image::RgbaImage, fit: Option<RasterFit>) -> image::RgbaImage {
    let Some(fit) = fit else {
        return pixels;
    };
    let (width, height) = pixels.dimensions();
    let ratios = |within: (u32, u32)| {
        (
            f64::from(within.0) / f64::from(width),
            f64::from(within.1) / f64::from(height),
        )
    };
    let scale = match fit {
        RasterFit::Inside(within) | RasterFit::Window(within) => {
            let (width_ratio, height_ratio) = ratios(within);
            f64::min(width_ratio, height_ratio)
        }
        RasterFit::Covering(within) => {
            let (width_ratio, height_ratio) = ratios(within);
            f64::max(width_ratio, height_ratio)
        }
    };
    if scale >= 1. {
        return pixels;
    }
    let side = |length: u32| ((f64::from(length) * scale).round() as u32).max(1);
    image::imageops::resize(
        &pixels,
        side(width),
        side(height),
        image::imageops::FilterType::Triangle,
    )
}

#[cfg(test)]
mod resource_limits {
    use super::*;

    #[test]
    fn rgba_expansion_is_bounded_before_allocation() {
        assert!(rgba_fits(4096, 4096, 64 << 20));
        assert!(!rgba_fits(4097, 4096, 64 << 20));
        assert!(!rgba_fits(u32::MAX, u32::MAX, 64 << 20));
        assert!(
            decode_image(&wire::ImageData::Rgba {
                width: u32::MAX,
                height: u32::MAX,
                pixels: Vec::new(),
            })
            .is_none()
        );
    }

    #[test]
    fn a_header_claiming_more_than_the_picture_bytes_is_refused_unallocated() {
        let side = 300_000u32;
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk = |kind: &[u8], data: &[u8]| {
            png.extend((data.len() as u32).to_be_bytes());
            let body = [kind, data].concat();
            png.extend(&body);
            let mut crc = 0xffff_ffffu32;
            for byte in &body {
                crc ^= u32::from(*byte);
                for _ in 0..8 {
                    crc = match crc & 1 {
                        1 => (crc >> 1) ^ 0xedb8_8320,
                        _ => crc >> 1,
                    };
                }
            }
            png.extend((!crc).to_be_bytes());
        };
        let header = [
            &side.to_be_bytes()[..],
            &side.to_be_bytes(),
            &[8, 6, 0, 0, 0],
        ]
        .concat();
        chunk(b"IHDR", &header);
        chunk(b"IDAT", &[0x78, 0x9c, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01]);
        chunk(b"IEND", &[]);
        assert!(decode_image(&wire::ImageData::Encoded(png)).is_none());
    }

    fn gif(delay_ms: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        let frame = |red: u8| {
            image::Frame::from_parts(
                image::RgbaImage::from_pixel(8, 4, image::Rgba([red, 0, 0, 255])),
                0,
                0,
                image::Delay::from_numer_denom_ms(delay_ms, 1),
            )
        };
        image::codecs::gif::GifEncoder::new(&mut bytes)
            .encode_frames([frame(10), frame(200)])
            .unwrap();
        bytes
    }

    #[test]
    fn every_frame_of_a_gif_is_decoded_with_its_delay() {
        let image = decode_image(&wire::ImageData::Encoded(gif(70))).unwrap();
        assert_eq!(image.frame_count(), 2);
        assert_eq!(image.delay(1), image::Delay::from_numer_denom_ms(70, 1));
        assert_ne!(image.as_bytes(0), image.as_bytes(1));
    }

    #[test]
    fn a_gif_frame_of_ten_milliseconds_or_less_plays_for_a_tenth_of_a_second() {
        for delay_ms in [0, 10] {
            let image = decode_image(&wire::ImageData::Encoded(gif(delay_ms))).unwrap();
            assert_eq!(image.delay(0), image::Delay::from_numer_denom_ms(100, 1));
        }
    }

    #[test]
    fn a_fitted_gif_keeps_every_frame_each_fitted() {
        let image = decode_fitted(&gif(70), RasterFit::Inside((4, 4))).unwrap();
        assert_eq!(image.frame_count(), 2);
        for frame in 0..2 {
            assert_eq!(image.as_bytes(frame).unwrap().len(), 4 * 2 * 4);
        }
    }

    #[test]
    fn the_cache_charges_each_raster_its_bytes_and_its_entry() {
        let budget = 10 * ENTRY_BYTES as u64 + 100;
        assert!(cache_fits(9, 100, 0, budget));
        assert!(!cache_fits(10, 100, 0, budget));
        assert!(!cache_fits(9, 100, 1, budget));
        assert!(!cache_fits(1, 0, usize::MAX, budget));
    }
}
