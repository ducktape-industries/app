//! A page's picture drawn anew: decoded, fitted to twice the box a preview shows it in, its
//! transparency on white, and written as a JPEG, so nobody it is shown to opens bytes a page chose.
use std::io::Cursor;

use image::{DynamicImage, ImageReader, Limits, Rgb, RgbImage, codecs::jpeg::JpegEncoder};

use crate::Picture;

pub(crate) const ACCEPT: &str = "image/png,image/jpeg,image/gif,image/webp";

const WIDEST: u32 = 720;
const TALLEST: u32 = 480;
const DECODED_BYTES_A_PHONE_SPARES: u64 = 128 << 20;

pub(crate) fn drawn_anew(bytes: &[u8]) -> Option<Picture> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(DECODED_BYTES_A_PHONE_SPARES);
    reader.limits(limits);
    let decoded = reader.decode().ok()?;
    let is_larger = decoded.width() > WIDEST || decoded.height() > TALLEST;
    let fitted = match is_larger {
        true => decoded.thumbnail(WIDEST, TALLEST),
        false => decoded,
    };
    let (width, height) = (fitted.width(), fitted.height());
    let mut jpeg = Vec::new();
    on_white(&fitted)
        .write_with_encoder(JpegEncoder::new(&mut jpeg))
        .ok()?;
    Some(Picture {
        jpeg,
        width,
        height,
    })
}

fn on_white(image: &DynamicImage) -> RgbImage {
    if !image.color().has_alpha() {
        return image.to_rgb8();
    }
    let rgba = image.to_rgba8();
    RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let [red, green, blue, alpha] = rgba.get_pixel(x, y).0;
        let opaque = u16::from(alpha);
        let over_white = |channel: u8| {
            let blended = (u16::from(channel) * opaque + 255 * (255 - opaque)) / 255;
            u8::try_from(blended).unwrap_or(u8::MAX)
        };
        Rgb([over_white(red), over_white(green), over_white(blue)])
    })
}
