//! What was copied in this app, as the clipboards of X11 and Wayland hand it to other programs.

use std::{
    io::Cursor,
    sync::{Arc, OnceLock},
};

use anyhow::{Context as _, Result};
use gpui::{
    BackgroundExecutor, ClipboardEntry, ClipboardItem, Image, ImageFormat, SMOOTH_SVG_SCALE_FACTOR,
    SvgRenderer,
};
use gpui_util::ResultExt as _;
use image::{
    DynamicImage, ImageDecoder as _, ImageEncoder as _, ImageReader, RgbaImage,
    codecs::png::PngEncoder,
};

/// What another program may ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OfferedAs {
    /// Text, in UTF-8.
    Text,
    /// A picture, in this format.
    Picture(ImageFormat),
}

/// A copied item. Many programs take no picture but a PNG, so one in another format is offered as a
/// PNG too, drawn as soon as it is copied, not once a program waits for it.
pub(crate) struct Copied {
    item: ClipboardItem,
    text: Option<String>,
    drawn_png: OnceLock<Option<Vec<u8>>>,
}

impl Copied {
    pub(crate) fn new(item: ClipboardItem, executor: &BackgroundExecutor) -> Arc<Self> {
        let copied = Arc::new(Self {
            text: item.text(),
            item,
            drawn_png: OnceLock::new(),
        });
        let drawn = copied.clone();
        executor
            .spawn(async move {
                let _ = drawn.bytes(OfferedAs::Picture(ImageFormat::Png));
            })
            .detach();
        copied
    }

    pub(crate) fn item(&self) -> &ClipboardItem {
        &self.item
    }

    pub(crate) fn offered_as(&self) -> Vec<OfferedAs> {
        let mut offered = Vec::from_iter(self.text.as_ref().map(|_| OfferedAs::Text));
        if let Some(picture) = self.picture() {
            offered.push(OfferedAs::Picture(picture.format));
            if picture.format != ImageFormat::Png {
                offered.push(OfferedAs::Picture(ImageFormat::Png));
            }
        }
        offered
    }

    pub(crate) fn bytes(&self, offered: OfferedAs) -> Option<&[u8]> {
        let format = match offered {
            OfferedAs::Text => return self.text.as_deref().map(str::as_bytes),
            OfferedAs::Picture(format) => format,
        };
        let picture = self.picture()?;
        if picture.format == format {
            return Some(&picture.bytes);
        }
        if format != ImageFormat::Png {
            return None;
        }
        self.drawn_png
            .get_or_init(|| {
                png_of(picture)
                    .context("a copied picture is not offered as a PNG")
                    .log_err()
            })
            .as_deref()
    }

    fn picture(&self) -> Option<&Image> {
        self.item.entries.iter().find_map(|entry| match entry {
            ClipboardEntry::Image(picture) => Some(picture),
            ClipboardEntry::String(_) | ClipboardEntry::ExternalPaths(_) => None,
        })
    }
}

fn png_of(picture: &Image) -> Result<Vec<u8>> {
    let mut png = Vec::new();
    let mut encoder = PngEncoder::new(&mut png);
    let drawn = match picture.format {
        ImageFormat::Svg => drawn_svg(&picture.bytes)?,
        _ => {
            let mut decoder = ImageReader::new(Cursor::new(&picture.bytes))
                .with_guessed_format()?
                .into_decoder()?;
            let orientation = decoder.orientation()?;
            if let Some(colors) = decoder.icc_profile()? {
                encoder.set_icc_profile(colors)?;
            }
            let mut drawn = DynamicImage::from_decoder(decoder)?;
            drawn.apply_orientation(orientation);
            drawn
        }
    };
    drawn.write_with_encoder(encoder)?;
    Ok(png)
}

fn drawn_svg(svg: &[u8]) -> Result<DynamicImage> {
    let its_own_size = 1. / SMOOTH_SVG_SCALE_FACTOR;
    let drawn = SvgRenderer::new(Arc::new(())).render_single_frame(svg, its_own_size)?;
    let mut pixels = drawn.as_bytes().context("nothing was drawn")?.to_vec();
    for bgra in pixels.chunks_exact_mut(4) {
        bgra.swap(0, 2);
    }
    let size = drawn.size();
    RgbaImage::from_raw(size.width.into(), size.height.into(), pixels)
        .map(DynamicImage::from)
        .context("a drawing is as large as it says")
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{ClipboardString, TestAppContext};
    use image::{Rgb, RgbImage, codecs::jpeg::JpegEncoder};

    const PNG: OfferedAs = OfferedAs::Picture(ImageFormat::Png);

    fn copied(format: ImageFormat, bytes: &[u8], cx: &TestAppContext) -> Arc<Copied> {
        let picture = Image::from_bytes(format, bytes.to_vec());
        Copied::new(ClipboardItem::new_image(&picture), &cx.background_executor)
    }

    fn pasted_png(copied: &Copied) -> RgbaImage {
        let png = copied.bytes(PNG).expect("it is offered as a PNG");
        assert_eq!(image::guess_format(png).unwrap(), image::ImageFormat::Png);
        image::load_from_memory(png).unwrap().into_rgba8()
    }

    #[gpui::test]
    fn a_picture_is_offered_as_it_is_and_as_a_png(cx: &mut TestAppContext) {
        let jpeg = include_bytes!("../../../gpui/examples/image/exif-orientation-rotate-180.jpg");
        let photo = copied(ImageFormat::Jpeg, jpeg, cx);
        let as_it_is = OfferedAs::Picture(ImageFormat::Jpeg);
        assert_eq!(photo.offered_as(), [as_it_is, PNG]);
        assert_eq!(photo.bytes(as_it_is), Some(&jpeg[..]));
        cx.run_until_parked();
        assert!(photo.drawn_png.get().is_some(), "drawn before it is asked");

        let pasted = pasted_png(&photo);
        assert_eq!(pasted.dimensions(), (16, 32));
        assert_eq!(pasted.get_pixel(0, 0).0, [255, 255, 255, 255]);
        assert_eq!(pasted.get_pixel(15, 31).0, [0, 0, 0, 255], "right side up");

        for not_offered in [
            OfferedAs::Text,
            OfferedAs::Picture(ImageFormat::Webp),
            OfferedAs::Picture(ImageFormat::Svg),
        ] {
            assert_eq!(photo.bytes(not_offered), None);
        }
    }

    #[gpui::test]
    fn a_png_is_handed_over_untouched(cx: &mut TestAppContext) {
        let shot = copied(ImageFormat::Png, b"any bytes", cx);
        assert_eq!(shot.offered_as(), [PNG]);
        assert_eq!(shot.bytes(PNG), Some(&b"any bytes"[..]));
    }

    #[gpui::test]
    fn the_png_keeps_the_colors_the_photo_was_taken_in(cx: &mut TestAppContext) {
        let mut jpeg = Vec::new();
        let mut encoder = JpegEncoder::new(&mut jpeg);
        encoder
            .set_icc_profile(b"wider than sRGB".to_vec())
            .unwrap();
        RgbImage::from_pixel(8, 8, Rgb([200, 40, 40]))
            .write_with_encoder(encoder)
            .unwrap();
        let photo = copied(ImageFormat::Jpeg, &jpeg, cx);
        let mut pasted = ImageReader::new(Cursor::new(photo.bytes(PNG).unwrap()))
            .with_guessed_format()
            .unwrap()
            .into_decoder()
            .unwrap();
        assert_eq!(
            pasted.icc_profile().unwrap().as_deref(),
            Some(&b"wider than sRGB"[..])
        );
    }

    #[gpui::test]
    fn a_drawing_is_offered_as_a_png_of_its_own_size(cx: &mut TestAppContext) {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="6" height="4">
            <rect width="6" height="4" fill="#38BDF8"/></svg>"##;
        let logo = copied(ImageFormat::Svg, svg, cx);
        assert_eq!(
            logo.offered_as(),
            [OfferedAs::Picture(ImageFormat::Svg), PNG]
        );
        let pasted = pasted_png(&logo);
        assert_eq!(pasted.dimensions(), (6, 4));
        assert_eq!(pasted.get_pixel(3, 2).0, [0x38, 0xBD, 0xF8, 0xFF]);
    }

    #[gpui::test]
    fn a_picture_that_cannot_be_drawn_is_still_offered_as_it_is(cx: &mut TestAppContext) {
        let broken = copied(ImageFormat::Webp, b"RIFF....WEBP", cx);
        assert_eq!(broken.bytes(PNG), None);
        let as_it_is = OfferedAs::Picture(ImageFormat::Webp);
        assert_eq!(broken.bytes(as_it_is), Some(&b"RIFF....WEBP"[..]));
    }

    #[gpui::test]
    fn words_and_a_picture_copied_together_are_both_offered(cx: &mut TestAppContext) {
        let item = ClipboardItem {
            entries: vec![
                ClipboardEntry::String(ClipboardString::new("a caption".to_owned())),
                ClipboardEntry::Image(Image::from_bytes(ImageFormat::Png, b"png".to_vec())),
            ],
        };
        let copied = Copied::new(item.clone(), &cx.background_executor);
        assert_eq!(copied.offered_as(), [OfferedAs::Text, PNG]);
        assert_eq!(copied.bytes(OfferedAs::Text), Some(&b"a caption"[..]));
        assert_eq!(copied.bytes(PNG), Some(&b"png"[..]));
        assert_eq!(copied.item(), &item);
    }
}
