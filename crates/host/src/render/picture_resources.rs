//! Decoding a view's picture (a raster, or an SVG drawn in its own colours) into a gpui
//! `RenderImage`, bounded by the device's picture memory setting (`backend::memory_bounds`),
//! and what the device viewer is handed of a picture it cannot show itself.
use super::*;
use image::{AnimationDecoder, ImageDecoder};
use resvg::tiny_skia::{Pixmap, Transform};

fn picture_bytes() -> u64 {
    crate::backend::memory_bounds().picture_bytes
}

fn rgba_fits(width: u32, height: u32, budget: u64) -> bool {
    (u64::from(width) * u64::from(height)).saturating_mul(4) <= budget
}

pub(super) fn decode_image(data: &wire::ImageData, fit: Option<RasterFit>) -> Option<RenderImage> {
    let frames = match data {
        wire::ImageData::Resource(_) | wire::ImageData::Refusal(_) | wire::ImageData::Blobs(_) => {
            return None;
        }
        wire::ImageData::Rgba {
            width,
            height,
            pixels,
        } => vec![image::Frame::new(fitted(
            image::RgbaImage::from_raw(*width, *height, pixels.clone())?,
            fit,
        ))],
        wire::ImageData::Encoded(bytes) => encoded(bytes, fit)?,
    };
    Some(rendered(frames))
}

fn encoded(bytes: &[u8], fit: Option<RasterFit>) -> Option<Vec<image::Frame>> {
    let budget = picture_bytes();
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    if reader.format().is_none() {
        let pixels = drawn_svg(bytes, fit, budget)?;
        return Some(vec![image::Frame::new(pixels)]);
    }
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

fn drawn_svg(bytes: &[u8], fit: Option<RasterFit>, budget: u64) -> Option<image::RgbaImage> {
    let tree = super::svg_check::parse(bytes).ok()?;
    let (width, height) = (tree.size().width(), tree.size().height());
    let inside = |room: Room| (room.within.0 as f32 / width).min(room.within.1 as f32 / height);
    let covering = |room: Room| (room.within.0 as f32 / width).max(room.within.1 as f32 / height);
    let scale = match fit {
        None => 1.,
        Some(RasterFit::Inside(room)) if room.laid_out => inside(room),
        Some(RasterFit::Covering(room)) if room.laid_out => covering(room),
        Some(RasterFit::Covering(room)) => room.scale.min(covering(room)),
        Some(RasterFit::Inside(room) | RasterFit::Window(room)) => room.scale.min(inside(room)),
    };
    let side = |length: f32| ((length * scale).round() as u32).max(1);
    let (drawn_width, drawn_height) = (side(width), side(height));
    if !rgba_fits(drawn_width, drawn_height, budget) {
        return None;
    }
    let mut pixmap = Pixmap::new(drawn_width, drawn_height)?;
    let transform = Transform::from_scale(drawn_width as f32 / width, drawn_height as f32 / height);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let pixels = (pixmap.pixels().iter())
        .flat_map(|pixel| {
            let color = pixel.demultiply();
            [color.red(), color.green(), color.blue(), color.alpha()]
        })
        .collect();
    image::RgbaImage::from_raw(drawn_width, drawn_height, pixels)
}

pub(crate) fn viewer_item(name: String, chunks: Vec<Vec<u8>>) -> (String, Vec<Vec<u8>>) {
    let raster = (chunks.first()).is_some_and(|first| image::guess_format(first).is_ok());
    let drawn = (!raster).then(|| svg_png(&chunks.concat())).flatten();
    match drawn {
        Some(png) => {
            let stem = name
                .rsplit_once('.')
                .map_or(name.as_str(), |(stem, _)| stem);
            (format!("{stem}.png"), vec![png])
        }
        None => (name, chunks),
    }
}

fn svg_png(bytes: &[u8]) -> Option<Vec<u8>> {
    let pixels = drawn_svg(bytes, None, picture_bytes())?;
    let mut png = Vec::new();
    (pixels.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)).ok()?;
    Some(png)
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

/// How a blob picture is decoded, by its object fit, within the device pixels its `Room` names.
#[derive(Clone, Copy)]
pub(super) enum RasterFit {
    /// Contain and ScaleDown: fitted inside the room.
    Inside(Room),
    /// Cover and Fill: covering the room.
    Covering(Room),
    /// None, drawn at the picture's own size: fitted inside the window, read once per picture.
    Window(Room),
}

/// The device pixels a picture is decoded within: the box it is laid out in, each side rounded up
/// to a power of two, where both sides are absolute (`laid_out`), else the window, only a bound;
/// and the window's device pixels per logical pixel.
#[derive(Clone, Copy)]
pub(super) struct Room {
    pub(super) within: (u32, u32),
    pub(super) laid_out: bool,
    pub(super) scale: f32,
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
            (absolute.to_pixels(window.rem_size()).min(whole), true)
        }
        _ => (whole, false),
    };
    let device_bucket = |length: Pixels| {
        let device = (f32::from(length) * scale).ceil().max(1.) as u32;
        device.checked_next_power_of_two().unwrap_or(u32::MAX)
    };
    let (width, width_laid_out) = drawn(style.size.width, viewport.width);
    let (height, height_laid_out) = drawn(style.size.height, viewport.height);
    let room = Room {
        within: (device_bucket(width), device_bucket(height)),
        laid_out: width_laid_out && height_laid_out,
        scale,
    };
    match fit {
        wire::ImageObjectFit::Contain | wire::ImageObjectFit::ScaleDown => RasterFit::Inside(room),
        wire::ImageObjectFit::Cover | wire::ImageObjectFit::Fill => RasterFit::Covering(room),
        wire::ImageObjectFit::None => RasterFit::Window(Room {
            within: (
                (f32::from(viewport.width) * scale) as u32,
                (f32::from(viewport.height) * scale) as u32,
            ),
            laid_out: false,
            scale,
        }),
    }
}

impl RasterFit {
    pub(super) fn drawn_box(self) -> (u8, (u32, u32), bool, u32) {
        match self {
            RasterFit::Inside(room) => (0, room.within, room.laid_out, room.scale.to_bits()),
            RasterFit::Covering(room) => (1, room.within, room.laid_out, room.scale.to_bits()),
            RasterFit::Window(room) => (2, (0, 0), false, room.scale.to_bits()),
        }
    }
}

pub(super) fn decode_fitted(bytes: &[u8], fit: RasterFit) -> Option<RenderImage> {
    encoded(bytes, Some(fit)).map(rendered)
}

fn fitted(pixels: image::RgbaImage, fit: Option<RasterFit>) -> image::RgbaImage {
    let Some(fit) = fit else {
        return pixels;
    };
    let (width, height) = pixels.dimensions();
    let ratios = |room: Room| {
        (
            f64::from(room.within.0) / f64::from(width),
            f64::from(room.within.1) / f64::from(height),
        )
    };
    let scale = match fit {
        RasterFit::Inside(room) | RasterFit::Window(room) => {
            let (width_ratio, height_ratio) = ratios(room);
            f64::min(width_ratio, height_ratio)
        }
        RasterFit::Covering(room) => {
            let (width_ratio, height_ratio) = ratios(room);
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
            decode_image(
                &wire::ImageData::Rgba {
                    width: u32::MAX,
                    height: u32::MAX,
                    pixels: Vec::new(),
                },
                None
            )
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
        assert!(decode_image(&wire::ImageData::Encoded(png), None).is_none());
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
        let image = decode_image(&wire::ImageData::Encoded(gif(70)), None).unwrap();
        assert_eq!(image.frame_count(), 2);
        assert_eq!(image.delay(1), image::Delay::from_numer_denom_ms(70, 1));
        assert_ne!(image.as_bytes(0), image.as_bytes(1));
    }

    #[test]
    fn a_gif_frame_of_ten_milliseconds_or_less_plays_for_a_tenth_of_a_second() {
        for delay_ms in [0, 10] {
            let image = decode_image(&wire::ImageData::Encoded(gif(delay_ms)), None).unwrap();
            assert_eq!(image.delay(0), image::Delay::from_numer_denom_ms(100, 1));
        }
    }

    fn laid_out(within: (u32, u32)) -> Room {
        Room {
            within,
            laid_out: true,
            scale: 1.,
        }
    }

    const BAR: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="#ff0000"/></svg>"##;

    #[test]
    fn an_svg_draws_in_its_own_colours_at_the_box_it_is_shown_in() {
        let image = decode_fitted(BAR, RasterFit::Inside(laid_out((80, 80)))).unwrap();
        assert_eq!(image.frame_count(), 1);
        let bytes = image.as_bytes(0).unwrap();
        assert_eq!(bytes.len(), 80 * 40 * 4);
        assert_eq!(&bytes[..4], &[0, 0, 255, 255], "red, in gpui's BGRA");
        let whole = decode_image(&wire::ImageData::Encoded(BAR.to_vec()), None).unwrap();
        assert_eq!(whole.as_bytes(0).unwrap().len(), 40 * 20 * 4);
        let covered = decode_fitted(BAR, RasterFit::Covering(laid_out((16, 16)))).unwrap();
        assert_eq!(covered.as_bytes(0).unwrap().len(), 32 * 16 * 4);
    }

    #[test]
    fn an_svg_whose_room_is_only_the_window_draws_at_its_own_size_in_device_pixels() {
        let window = Room {
            within: (4096, 2048),
            laid_out: false,
            scale: 2.,
        };
        for fit in [
            RasterFit::Covering(window),
            RasterFit::Inside(window),
            RasterFit::Window(window),
        ] {
            let image = decode_fitted(BAR, fit).unwrap();
            assert_eq!(image.as_bytes(0).unwrap().len(), 80 * 40 * 4);
        }
        let small = Room {
            within: (40, 40),
            ..window
        };
        let capped = decode_fitted(BAR, RasterFit::Inside(small)).unwrap();
        assert_eq!(
            capped.as_bytes(0).unwrap().len(),
            40 * 20 * 4,
            "never past the bound"
        );
    }

    #[test]
    fn an_svg_the_gate_refuses_or_past_the_budget_draws_nothing() {
        let naming = br#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="4" height="4"><image href="file:///etc/passwd" width="4" height="4"/></svg>"#;
        assert!(decode_fitted(naming, RasterFit::Inside(laid_out((8, 8)))).is_none());
        assert!(decode_fitted(b"plain words", RasterFit::Inside(laid_out((8, 8)))).is_none());
        assert!(drawn_svg(BAR, None, 40 * 20 * 4 - 1).is_none());
    }

    #[test]
    fn the_device_viewer_is_handed_an_svg_as_the_png_drawn_of_it() {
        let (name, chunks) = viewer_item(
            "plan.v2.svg".into(),
            vec![BAR[..30].to_vec(), BAR[30..].to_vec()],
        );
        assert_eq!(name, "plan.v2.png");
        let [png] = &chunks[..] else {
            panic!("one png");
        };
        let drawn = image::load_from_memory_with_format(png, image::ImageFormat::Png).unwrap();
        assert_eq!((drawn.width(), drawn.height()), (40, 20));
        let gif = gif(70);
        let kept = viewer_item("a.gif".into(), vec![gif.clone()]);
        assert_eq!(kept, ("a.gif".to_owned(), vec![gif]));
    }

    #[test]
    fn a_fitted_gif_keeps_every_frame_each_fitted() {
        let image = decode_fitted(&gif(70), RasterFit::Inside(laid_out((4, 4)))).unwrap();
        assert_eq!(image.frame_count(), 2);
        for frame in 0..2 {
            assert_eq!(image.as_bytes(frame).unwrap().len(), 4 * 2 * 4);
        }
    }
}
