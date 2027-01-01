//! Decoding a view's picture (a raster, upright as its EXIF orientation says, or an SVG drawn in
//! its own colours) into a gpui `RenderImage`, bounded by the device's memory settings (`backend::memory_bounds`), one held in
//! fewer pixels, what the device viewer is handed, and a picture made small (`file.shrink`).
use super::gif_frames::GifFrames;
use super::pictures::Rasters;
use super::*;
use gpui_kit::DevicePixels;
use image::ImageDecoder;
use image::imageops::FilterType;
use image::metadata::Orientation;
use resvg::tiny_skia::{Pixmap, Transform};

fn picture_bytes() -> u64 {
    crate::backend::memory_bounds().picture_bytes
}

pub(super) fn rgba_bytes(width: u32, height: u32) -> u64 {
    (u64::from(width) * u64::from(height)).saturating_mul(4)
}

pub(super) fn rgba_fits(width: u32, height: u32, budget: u64) -> bool {
    rgba_bytes(width, height) <= budget
}

pub(super) fn decode_image(data: &wire::ImageData, fit: Option<RasterFit>) -> Option<RenderImage> {
    match data {
        wire::ImageData::Resource(_) | wire::ImageData::Refusal(_) | wire::ImageData::Blobs(_) => {
            None
        }
        wire::ImageData::Rgba {
            width,
            height,
            pixels,
        } => {
            let pixels = image::RgbaImage::from_raw(*width, *height, pixels.clone())?;
            Some(rendered(fitted(pixels, fit)))
        }
        wire::ImageData::Encoded(bytes) => decoded(bytes, fit),
    }
}

fn decoded(bytes: &[u8], fit: Option<RasterFit>) -> Option<RenderImage> {
    let moving = match image::guess_format(bytes) {
        Ok(image::ImageFormat::Gif) => moving(bytes, fit),
        _ => None,
    };
    moving.or_else(|| encoded(bytes, fit).map(rendered))
}

fn moving(gif: &[u8], fit: Option<RasterFit>) -> Option<RenderImage> {
    let frames = GifFrames::new(gif, fit, Rasters::pixel_budget(picture_bytes()))?;
    let held_beside_frames = frames.held_beside_frames();
    RenderImage::moving(frames, held_beside_frames)
}

fn decode_bytes() -> u64 {
    crate::backend::memory_bounds().picture_decode_bytes
}

/// An encoded raster with only its header read, and how it is turned upright.
fn opened(bytes: &[u8]) -> Option<(impl ImageDecoder, Orientation)> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::no_limits();
    limits.max_alloc = Some(decode_bytes());
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let turn = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    Some((decoder, turn))
}

/// The sides of a picture in its own pixels, upright. An SVG has none: it is as fine as its box asks.
pub(super) fn own_sides(data: &wire::ImageData) -> Option<(u32, u32)> {
    match data {
        wire::ImageData::Resource(_) | wire::ImageData::Refusal(_) | wire::ImageData::Blobs(_) => {
            None
        }
        wire::ImageData::Rgba { width, height, .. } => Some((*width, *height)),
        wire::ImageData::Encoded(bytes) => {
            let (decoder, turn) = opened(bytes)?;
            Some(turned(decoder.dimensions(), turn))
        }
    }
}

fn encoded(bytes: &[u8], fit: Option<RasterFit>) -> Option<image::RgbaImage> {
    if image::guess_format(bytes).is_err() {
        return drawn_svg(bytes, fit, picture_bytes());
    }
    let (decoder, turn) = opened(bytes)?;
    let sides = decoder.dimensions();
    if decoder.total_bytes() > decode_bytes() {
        return None;
    }
    let picture = image::DynamicImage::from_decoder(decoder).ok()?;
    let upright = turned(sides, turn);
    let (width, height) = turned(fit.map_or(upright, |fit| fit.decoded_sides(upright)), turn);
    let mut fitted = match (width, height) == sides {
        true => picture,
        false => picture.resize_exact(width, height, FilterType::Triangle),
    };
    fitted.apply_orientation(turn);
    Some(fitted.into_rgba8())
}

fn turned((width, height): (u32, u32), turn: Orientation) -> (u32, u32) {
    match turn {
        Orientation::Rotate90
        | Orientation::Rotate270
        | Orientation::Rotate90FlipH
        | Orientation::Rotate270FlipH => (height, width),
        Orientation::NoTransforms
        | Orientation::Rotate180
        | Orientation::FlipHorizontal
        | Orientation::FlipVertical => (width, height),
    }
}

pub(super) fn halved(whole: RenderImage, halvings: u32) -> RenderImage {
    if halvings == 0 {
        return whole;
    }
    let room = whole.bytes() >> halvings;
    let still = whole.into_still();
    if still.bytes() <= room {
        return still;
    }
    let sides = still.size();
    let scale = (room as f64 / still.bytes() as f64).sqrt();
    let fewer = |side: DevicePixels| ((f64::from(side.0) * scale) as u32).max(1);
    let (width, height) = (u32::from(sides.width), u32::from(sides.height));
    let pixels = (still.as_bytes())
        .and_then(|bytes| image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(width, height, bytes))
        .map(|pixels| {
            let (width, height) = (fewer(sides.width), fewer(sides.height));
            image::imageops::resize(&pixels, width, height, FilterType::Triangle)
        });
    match pixels {
        Some(pixels) => RenderImage::of_fewer_pixels(image::Frame::new(pixels), sides),
        None => still,
    }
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
        Some(fit) if fit.room().laid_out => Rasters::pixel_budget(budget),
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
    let picture = encoded(bytes, None);
    let pixels = picture.ok_or("the blobs hold no picture this host can decode")?;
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

pub(super) fn bgra(mut pixels: image::RgbaImage) -> image::RgbaImage {
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    pixels
}

/// gpui draws a picture at another size by mixing neighbours, their colours apart from how much each
/// shows. So a clear pixel beside a shown one has that one's colour: with the black it has otherwise,
/// a dark line stands round a pale shape.
fn colors_clear_edges(pixels: &mut image::RgbaImage) {
    let (width, height) = pixels.dimensions();
    let beside = |at: u32, sides: u32| at.saturating_sub(1)..(at + 2).min(sides);
    // How much shows in each column of a row and the rows beside it.
    let mut shows = vec![0_u8; width as usize];
    for y in 0..height {
        shows.fill(0);
        let line = 4 * width as usize;
        let rows = beside(y, height);
        let near = &pixels.as_raw()[rows.start as usize * line..rows.end as usize * line];
        for row in near.chunks_exact(line) {
            for (shows, pixel) in shows.iter_mut().zip(row.chunks_exact(4)) {
                *shows |= pixel[3];
            }
        }
        for x in 0..width {
            let columns = beside(x, width);
            let is_near = { &shows[columns.start as usize..columns.end as usize] }
                .iter()
                .any(|shows| *shows > 0);
            if !is_near || pixels.get_pixel(x, y).0[3] > 0 {
                continue;
            }
            let around = rows
                .clone()
                .flat_map(|y| columns.clone().map(move |x| (x, y)));
            let [red, green, blue, _] = mean(around.map(|(x, y)| pixels.get_pixel(x, y)));
            pixels.put_pixel(x, y, image::Rgba([red, green, blue, 0]));
        }
    }
}

fn rendered(mut pixels: image::RgbaImage) -> RenderImage {
    if pixels.pixels().any(|pixel| pixel.0[3] == 0) {
        colors_clear_edges(&mut pixels);
    }
    RenderImage::new(vec![image::Frame::new(bgra(pixels))])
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
    extent: super::extent::Extent,
    fit: wire::ImageObjectFit,
    window: &Window,
) -> RasterFit {
    let viewport = window.viewport_size();
    let scale = window.scale_factor();
    let device_bucket = |length: Pixels| {
        let device = (f32::from(length) * scale).ceil().max(1.) as u32;
        device.checked_next_power_of_two().unwrap_or(u32::MAX)
    };
    let (width, height, laid_out) = match (extent.width, extent.height) {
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
    pub(super) fn decoded_sides(self, (width, height): (u32, u32)) -> (u32, u32) {
        let scale = self.scale(f64::from(width), f64::from(height)).min(1.);
        let side = |length: u32| ((f64::from(length) * scale).round() as u32).max(1);
        (side(width), side(height))
    }

    /// Whether a raster decoded for another box can be drawn until this one's lands: not where the
    /// picture is drawn at its own size, which is then how many pixels the raster has.
    pub(super) fn takes_another_size(self) -> bool {
        !matches!(self, Self::Window(_))
    }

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

pub(super) fn decode_sides(bytes: &[u8], sides: &[u32]) -> Option<Vec<RenderImage>> {
    let largest = sides.iter().copied().max()?;
    let pixels = encoded(bytes, Some(inside(largest)))?;
    let at = |side: &u32| rendered(fitted(pixels.clone(), Some(inside(*side))));
    Some(sides.iter().map(at).collect())
}

pub(super) fn inside(side: u32) -> RasterFit {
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
    let (width, height) = fit.decoded_sides(pixels.dimensions());
    if pixels.dimensions() == (width, height) {
        return pixels;
    }
    image::imageops::resize(&pixels, width, height, FilterType::Triangle)
}

#[cfg(test)]
mod resource_limits {
    use super::*;

    fn decode_fitted(bytes: &[u8], fit: RasterFit) -> Option<RenderImage> {
        decoded(bytes, Some(fit))
    }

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
    fn a_header_claiming_more_than_a_decode_may_take_is_refused_unallocated() {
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
    fn a_photo_larger_than_the_picture_memory_decodes_to_the_box_it_is_drawn_in() {
        crate::backend::hold_pictures_in(4 << 20);
        let (width, height) = (1428, 1071);
        assert!(!rgba_fits(width, height, picture_bytes()));
        let mut photo = Vec::new();
        image::RgbImage::from_pixel(width, height, image::Rgb([200, 60, 20]))
            .write_to(
                &mut std::io::Cursor::new(&mut photo),
                image::ImageFormat::Jpeg,
            )
            .unwrap();
        let drawn = decode_fitted(&photo, RasterFit::Inside(laid_out((512, 512)))).unwrap();
        assert_eq!(drawn.size(), size(512.into(), 384.into()));
    }

    fn taken_upright(width: u32, height: u32) -> Vec<u8> {
        let on_its_side = image::RgbImage::from_fn(width, height, |x, _| match x < width / 2 {
            true => image::Rgb([220, 20, 20]),
            false => image::Rgb([20, 20, 220]),
        });
        let mut photo = Vec::new();
        on_its_side
            .write_to(
                &mut std::io::Cursor::new(&mut photo),
                image::ImageFormat::Jpeg,
            )
            .unwrap();
        let turned_right =
            b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
        let mut kept = vec![0xff, 0xe1];
        kept.extend((turned_right.len() as u16 + 2).to_be_bytes());
        kept.extend(turned_right);
        photo.splice(2..2, kept);
        photo
    }

    #[test]
    fn a_photo_taken_upright_is_decoded_upright() {
        let photo = taken_upright(400, 300);
        let whole = encoded(&photo, None).unwrap();
        assert_eq!(whole.dimensions(), (300, 400));
        let sides = own_sides(&wire::ImageData::Encoded(photo.clone()));
        assert_eq!(sides, Some((300, 400)));
        let red = |pixel: &image::Rgba<u8>| pixel.0[0] > pixel.0[2];
        assert!(red(whole.get_pixel(150, 40)), "the photo's top is not up");
        assert!(!red(whole.get_pixel(150, 360)));
        let drawn = decode_fitted(&photo, RasterFit::Inside(laid_out((150, 100)))).unwrap();
        assert_eq!(drawn.size(), size(75.into(), 100.into()));
    }

    #[test]
    fn a_picture_held_in_fewer_pixels_is_laid_out_as_it_was() {
        let sides = size(300.into(), 100.into());
        let picture = || rendered(image::RgbaImage::from_pixel(300, 100, image::Rgba([9; 4])));
        assert_eq!(halved(picture(), 0).bytes(), 300 * 100 * 4);
        for halvings in 1..20 {
            let held = halved(picture(), halvings);
            let most = (300 * 100 * 4) >> halvings;
            assert!(held.bytes() <= most.max(4 * 3), "{halvings} halvings");
            assert_eq!(held.size(), sides);
            assert_eq!(held.as_bytes().unwrap()[..4], [9; 4]);
        }
    }

    #[test]
    fn a_clear_pixel_beside_a_shown_one_has_its_colour() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="6" height="5"><rect x="2" y="2" width="2" height="1" fill="#ffc247"/></svg>"##;
        let drawn = decode_image(&wire::ImageData::Encoded(svg.to_vec()), None).unwrap();
        let bytes = drawn.as_bytes().unwrap();
        let pixels: Vec<&[u8]> = bytes.chunks_exact(4).collect();
        for (at, pixel) in pixels.iter().enumerate() {
            let (x, y) = (at % 6, at / 6);
            let expected: [u8; 4] = match (x, y) {
                (2..=3, 2) => [0x47, 0xc2, 0xff, 255],
                (1..=4, 1..=3) => [0x47, 0xc2, 0xff, 0],
                _ => [0; 4],
            };
            assert_eq!(*pixel, expected, "at {x}, {y}");
        }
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
    fn a_gif_moves_and_holds_its_file_its_canvas_and_two_frames() {
        let gif = gif(70);
        let image = decode_image(&wire::ImageData::Encoded(gif.clone()), None).unwrap();
        assert!(image.moves());
        assert_eq!(image.bytes(), gif.len() + 3 * 8 * 4 * 4);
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
            let fit = |width| {
                let sheet = size(Some(px(width)), Some(px(64.)));
                raster_fit(sheet, wire::ImageObjectFit::Contain, window)
            };
            let detail = fit(512.);
            assert_ne!(detail.drawn_box(), fit(64.).drawn_box());
            let stripes = image::RgbaImage::from_fn(512, 64, |x, _| {
                image::Rgba([if matches!(x, 508 | 510) { 255 } else { 0 }, 0, 0, 255])
            });
            let thumbnail = fitted(stripes.clone(), Some(fit(64.)));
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
        let budget = Rasters::pixel_budget(64 << 20);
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
        let bytes = image.as_bytes().unwrap();
        assert_eq!(bytes.len(), 80 * 40 * 4);
        assert_eq!(&bytes[..4], &[0, 0, 255, 255], "red, in gpui's BGRA");
        let whole = decode_image(&wire::ImageData::Encoded(BAR.to_vec()), None).unwrap();
        assert_eq!(whole.as_bytes().unwrap().len(), 40 * 20 * 4);
        let covered = decode_fitted(BAR, RasterFit::Covering(laid_out((16, 16)))).unwrap();
        assert_eq!(covered.as_bytes().unwrap().len(), 32 * 16 * 4);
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
            assert_eq!(image.as_bytes().unwrap().len(), 80 * 40 * 4);
        }
        let small = Room {
            within: (40, 40),
            ..window
        };
        let capped = decode_fitted(BAR, RasterFit::Inside(small)).unwrap();
        assert_eq!(
            capped.as_bytes().unwrap().len(),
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
    fn a_fitted_gif_moves_at_the_size_it_is_drawn_in() {
        let image = decode_fitted(&gif(70), RasterFit::Inside(laid_out((4, 4)))).unwrap();
        assert!(image.moves());
        assert_eq!(image.size(), size(4.into(), 2.into()));
    }
}
