//! Decoding a view's picture (a raster, or an SVG drawn in its own colours) into a gpui
//! `RenderImage`, bounded by the device's picture memory setting (`backend::memory_bounds`),
//! what the device viewer is handed of a picture it cannot show itself, and one made small (`file.shrink`).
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

fn svg_dimensions(
    width: f32,
    height: f32,
    fit: Option<RasterFit>,
    budget: u64,
) -> Option<(u32, u32)> {
    let scale = fit.map_or(1., |fit| {
        let target = fit.scale(f64::from(width), f64::from(height));
        match fit.room().laid_out {
            true => target,
            false => target.min(f64::from(fit.room().scale)),
        }
    });
    let sides = |factor: f64| {
        let side = |length: f32| ((f64::from(length) * factor).round() as u32).max(1);
        (side(width), side(height))
    };
    let requested = sides(scale);
    if rgba_fits(requested.0, requested.1, budget) {
        return Some(requested);
    }
    let can_reduce = fit.is_some_and(|fit| fit.room().laid_out) && rgba_fits(1, 1, budget);
    if !can_reduce {
        return None;
    }
    let mut fits = 0_u64;
    let mut exceeds = scale.to_bits();
    while exceeds - fits > 1 {
        let middle = fits.midpoint(exceeds);
        let (w, h) = sides(f64::from_bits(middle));
        if rgba_fits(w, h, budget) {
            fits = middle;
        } else {
            exceeds = middle;
        }
    }
    Some(sides(f64::from_bits(fits)))
}

fn drawn_svg(bytes: &[u8], fit: Option<RasterFit>, budget: u64) -> Option<image::RgbaImage> {
    let tree = super::svg_check::parse(bytes).ok()?;
    let (width, height) = (tree.size().width(), tree.size().height());
    let available = match fit {
        Some(fit) if fit.room().laid_out => super::pictures::Rasters::pixel_budget(budget),
        _ => budget,
    };
    let (drawn_width, drawn_height) = svg_dimensions(width, height, fit, available)?;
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

pub(crate) fn shrunk(bytes: &[u8], columns: u32, rows: u32) -> Result<Vec<[u8; 4]>, &'static str> {
    let picture = encoded(bytes, None).and_then(|frames| frames.into_iter().next());
    let pixels = picture.ok_or("the blobs hold no picture this host can decode")?;
    let pixels = pixels.into_buffer();
    let (width, height) = pixels.dimensions();
    let fits = (1..=width).contains(&columns) & (1..=height).contains(&rows);
    if !fits {
        return Err("a grid has a cell or more each way, and no more than the picture has pixels");
    }
    let cell = |row, column| {
        let across = covered(column, columns, width);
        let down = covered(row, rows, height);
        mean(
            down.flat_map(|y| across.clone().map(move |x| (x, y)))
                .map(|(x, y)| pixels.get_pixel(x, y)),
        )
    };
    let cells = (0..rows).flat_map(|row| (0..columns).map(move |column| (row, column)));
    Ok(cells.map(|(row, column)| cell(row, column)).collect())
}

fn covered(cell: u32, cells: u32, pixels: u32) -> std::ops::Range<u32> {
    let edge = |cell: u32| u64::from(cell) * u64::from(pixels);
    let from = edge(cell) / u64::from(cells);
    let to = edge(cell + 1).div_ceil(u64::from(cells));
    from as u32..to as u32
}

fn mean<'a>(pixels: impl Iterator<Item = &'a image::Rgba<u8>>) -> [u8; 4] {
    let (mut sums, mut shown, mut count) = ([0u64; 3], 0u64, 0u64);
    for image::Rgba([red, green, blue, alpha]) in pixels {
        let alpha = u64::from(*alpha);
        shown += alpha;
        count += 1;
        for (sum, part) in sums.iter_mut().zip([red, green, blue]) {
            *sum += u64::from(*part) * alpha;
        }
    }
    let [red, green, blue] = sums.map(|sum| sum.checked_div(shown).unwrap_or_default() as u8);
    let alpha = shown.checked_div(count).unwrap_or_default() as u8;
    [red, green, blue, alpha]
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

#[derive(Clone, Copy)]
pub(super) struct Room {
    pub(super) within: (u32, u32),
    pub(super) laid_out: bool,
    pub(super) scale: f32,
    max_side: u32,
}

pub(super) fn raster_fit(
    style: &gpui_kit::StyleRefinement,
    fit: wire::ImageObjectFit,
    window: &Window,
) -> RasterFit {
    let viewport = window.viewport_size();
    let scale = window.scale_factor();
    let drawn = |length: Option<gpui_kit::Length>| match length {
        Some(gpui_kit::Length::Definite(gpui_kit::DefiniteLength::Absolute(absolute))) => {
            Some(absolute.to_pixels(window.rem_size()))
        }
        _ => None,
    };
    let device_bucket = |length: Pixels| {
        let device = (f32::from(length) * scale).ceil().max(1.) as u32;
        device.checked_next_power_of_two().unwrap_or(u32::MAX)
    };
    let (width, height, laid_out) = match (drawn(style.size.width), drawn(style.size.height)) {
        (Some(width), Some(height)) => (width, height, true),
        (width, height) => (
            width.unwrap_or(viewport.width).min(viewport.width),
            height.unwrap_or(viewport.height).min(viewport.height),
            false,
        ),
    };
    let room = Room {
        within: (device_bucket(width), device_bucket(height)),
        laid_out,
        max_side: window.max_image_side(),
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
            ..room
        }),
    }
}

impl RasterFit {
    fn room(self) -> Room {
        match self {
            Self::Inside(room) | Self::Covering(room) | Self::Window(room) => room,
        }
    }

    fn scale(self, width: f64, height: f64) -> f64 {
        let room = self.room();
        let x = f64::from(room.within.0) / width;
        let y = f64::from(room.within.1) / height;
        let requested = match self {
            Self::Inside(_) | Self::Window(_) => x.min(y),
            Self::Covering(_) => x.max(y),
        };
        requested.min(f64::from(room.max_side) / width.max(height))
    }

    pub(super) fn drawn_box(self) -> (u8, (u32, u32), bool, u32, u32) {
        let room = self.room();
        let (kind, within) = match self {
            Self::Inside(_) => (0, room.within),
            Self::Covering(_) => (1, room.within),
            Self::Window(_) => (2, (0, 0)),
        };
        (
            kind,
            within,
            room.laid_out,
            room.scale.to_bits(),
            room.max_side,
        )
    }
}

pub(super) fn decode_fitted(bytes: &[u8], fit: RasterFit) -> Option<RenderImage> {
    encoded(bytes, Some(fit)).map(rendered)
}

pub(crate) fn decode_square(bytes: &[u8], side: u32) -> Option<RenderImage> {
    decode_fitted(bytes, inside(side))
}

pub(super) fn decode_sides<const N: usize>(
    bytes: &[u8],
    sides: [u32; N],
) -> Option<[RenderImage; N]> {
    let largest = sides.into_iter().max()?;
    let still = encoded(bytes, Some(inside(largest)))?.into_iter().next()?;
    let pixels = still.into_buffer();
    Some(sides.map(|side| {
        let pixels = fitted(pixels.clone(), Some(inside(side)));
        rendered(vec![image::Frame::new(pixels)])
    }))
}

fn inside(side: u32) -> RasterFit {
    RasterFit::Inside(Room {
        within: (side, side),
        laid_out: true,
        scale: 1.,
        max_side: side,
    })
}

fn fitted(pixels: image::RgbaImage, fit: Option<RasterFit>) -> image::RgbaImage {
    let Some(fit) = fit else {
        return pixels;
    };
    let (width, height) = pixels.dimensions();
    let scale = fit.scale(f64::from(width), f64::from(height));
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

    #[test]
    fn a_picture_made_small_is_the_mean_of_each_cell_by_what_shows_of_its_pixels() {
        let png = |pixels: image::RgbaImage| {
            let mut png = Vec::new();
            let mut out = std::io::Cursor::new(&mut png);
            pixels.write_to(&mut out, image::ImageFormat::Png).unwrap();
            png
        };
        let told = |pixels, columns, rows| shrunk(&png(pixels), columns, rows);
        let sky = image::RgbaImage::from_fn(2, 4, |x, y| match (x, y) {
            (_, 2..) => image::Rgba([10, 60, 20, 255]),
            (0, _) => image::Rgba([40, 90, 200, 255]),
            _ => image::Rgba([60, 110, 220, 255]),
        });
        let halves = vec![[50, 100, 210, 255], [10, 60, 20, 255]];
        assert_eq!(told(sky.clone(), 1, 2), Ok(halves));
        let sides = vec![[25, 75, 110, 255], [35, 85, 120, 255]];
        assert_eq!(told(sky.clone(), 2, 1), Ok(sides));
        let as_it_is: Vec<_> = sky.pixels().map(|pixel| pixel.0).collect();
        assert_eq!(told(sky.clone(), 2, 4), Ok(as_it_is));
        let thirds = vec![[50, 100, 210, 255], [30, 80, 115, 255], [10, 60, 20, 255]];
        assert_eq!(told(sky.clone(), 1, 3), Ok(thirds));
        for (columns, rows) in [(0, 1), (1, 0), (3, 1), (1, 5), (u32::MAX, u32::MAX)] {
            assert!(
                told(sky.clone(), columns, rows).is_err(),
                "{columns} by {rows}"
            );
        }
        let line = image::RgbaImage::from_fn(2, 1, |x, _| match x {
            0 => image::Rgba([200, 0, 0, 255]),
            _ => image::Rgba([0, 255, 0, 0]),
        });
        assert_eq!(told(line, 1, 1), Ok(vec![[200, 0, 0, 127]]));
        assert!(shrunk(b"no picture", 1, 1).is_err());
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

    struct Sheet;

    impl Render for Sheet {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[gpui_kit::test]
    fn a_clipped_sheet_retains_detail_beyond_the_window(cx: &mut gpui_kit::TestAppContext) {
        cx.update(gpui_kit::init);
        let window = cx.open_window(size(px(64.), px(64.)), |_, _| Sheet);
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(|window, _| {
            let fit = |width, left| {
                let mut image = div().absolute().left(px(left)).w(px(width)).h(px(64.));
                raster_fit(image.style(), wire::ImageObjectFit::Contain, window)
            };
            let detail = fit(512., -448.);
            assert_eq!(detail.drawn_box(), fit(512., 0.).drawn_box());
            assert_ne!(detail.drawn_box(), fit(64., 0.).drawn_box());
            let stripes = image::RgbaImage::from_fn(512, 64, |x, _| {
                image::Rgba([if matches!(x, 508 | 510) { 255 } else { 0 }, 0, 0, 255])
            });
            let thumbnail = fitted(stripes.clone(), Some(fit(64., 0.)));
            assert!(thumbnail.width() < stripes.width());
            let full = fitted(stripes, Some(detail));
            assert_eq!(full.dimensions(), (512, 64));
            assert_eq!([508, 509, 510].map(|x| full[(x, 0)][0]), [255, 0, 255]);
        });
    }

    #[test]
    fn the_atlas_bounds_both_fits_even_for_the_long_edge_of_a_cover() {
        let room = Room {
            max_side: 80,
            ..laid_out((200, 200))
        };
        for fit in [RasterFit::Inside(room), RasterFit::Covering(room)] {
            let sheet = fitted(image::RgbaImage::new(400, 200), Some(fit));
            assert_eq!(sheet.dimensions(), (80, 40));
            let vector = drawn_svg(BAR, Some(fit), picture_bytes()).unwrap();
            assert_eq!(vector.dimensions(), (80, 40));
            assert!(drawn_svg(BAR, Some(fit), 0).is_none());
        }
    }

    #[test]
    fn increasing_an_svg_box_never_loses_detail_when_a_bucket_exceeds_memory() {
        let budget = super::super::pictures::Rasters::pixel_budget(64 << 20);
        let pixels = budget / 4;
        let draw = |within| {
            let fit = RasterFit::Inside(Room {
                max_side: 8192,
                ..laid_out(within)
            });
            svg_dimensions(3., 2., Some(fit), budget).unwrap()
        };
        let before = draw((4096, 4096));
        assert_eq!(before, (4096, 2731));
        let (w, h) = draw((8192, 4096));
        assert!(w >= 4098 && h >= 2732);
        assert!(u64::from(w) * u64::from(h) <= pixels);
        assert!(u64::from(w + 1) * u64::from(h) > pixels);
        assert_eq!(draw((8192, 8192)), (w, h));
    }

    #[test]
    fn the_largest_scale_accounts_for_rounding_both_sides() {
        let fit = Some(RasterFit::Inside(laid_out((128, 128))));
        let cases = [
            (1, (1, 1)),
            (2, (2, 1)),
            (4, (2, 2)),
            (5, (2, 2)),
            (6, (3, 2)),
        ];
        for (pixels, expected) in cases {
            let actual = svg_dimensions(3., 2., fit, pixels * 4);
            assert_eq!(actual, Some(expected));
        }
    }

    fn laid_out(within: (u32, u32)) -> Room {
        Room {
            within,
            max_side: u32::MAX,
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
            max_side: u32::MAX,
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
