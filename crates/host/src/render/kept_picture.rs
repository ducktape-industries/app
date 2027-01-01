//! A picture this device keeps, held decoded at each size the app draws it in, so it is there in the frame that asks for
//! it: a network's logo (`network_mark.rs`), and the picture of the account this device holds there.
use super::picture_resources::{bgra, decode_sides};
use crate::memory::{Gauge, Group};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use gpui_kit::{
    AnyElement, App, Bounds, Corners, IntoElement, ObjectFit, Pixels, RenderImage, Styled, Window,
    canvas,
};
use image::imageops::FilterType;
use std::io::Cursor;
use std::sync::Arc;

pub(crate) const LOGO_SIDES: &[u32] = &[64, 128, 256, 512];
pub(crate) const FACE_SIDES: &[u32] = &[64, 128, 256];

/// A picture by the digest its network names; still, whatever file it came from.
#[derive(Clone)]
pub struct KeptPicture {
    digest: [u8; 32],
    sizes: Arc<[Arc<RenderImage>]>,
    _held: Arc<Gauge>,
}

impl PartialEq for KeptPicture {
    fn eq(&self, other: &Self) -> bool {
        self.digest == other.digest
    }
}

impl Eq for KeptPicture {}

impl std::fmt::Debug for KeptPicture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let digest = noded_client::hex::hex_encode(&self.digest);
        f.debug_tuple("KeptPicture").field(&digest).finish()
    }
}

/// What a network or an account wears wherever the app draws it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Worn {
    /// It has no picture that can be drawn: for a network the app's mark over a window or in its middle and a
    /// letter in its place, for an account the pattern its name makes.
    #[default]
    Nothing,
    /// The one this device kept is still being read, or nobody has said yet whether there is one: nothing stands in for it.
    Unread,
    /// Its own picture.
    Picture(KeptPicture),
}

impl KeptPicture {
    pub(crate) fn decoded(digest: [u8; 32], bytes: &[u8], sides: &[u32]) -> Option<Self> {
        let sizes: Arc<[_]> = (decode_sides(bytes, sides)?.into_iter())
            .map(Arc::new)
            .collect();
        let name = format!(
            "kept picture {}",
            noded_client::hex::hex_encode(&digest[..4])
        );
        let held = crate::memory::track(Group::Rasters, name, None);
        held.set(sizes.iter().map(|image| image.bytes() as u64).sum(), None);
        Some(Self {
            digest,
            sizes,
            _held: held,
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn of_shade(shade: u8) -> Self {
        let square = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><path fill="#{shade:02x}0000" d="M0 0h8v8H0z"/></svg>"##
        );
        Self::decoded([shade; 32], square.as_bytes(), LOGO_SIDES).expect("a square is drawn")
    }

    pub(crate) fn digest(&self) -> [u8; 32] {
        self.digest
    }

    /// A PNG of it in base64, whole in the middle of a square `side` wide and clear around it, for what the system draws
    /// with no window open.
    pub fn squared(&self, side: u32) -> Option<String> {
        if side == 0 {
            return None;
        }
        let sides = |image: &RenderImage| {
            let size = image.size();
            (u32::from(size.width), u32::from(size.height))
        };
        let as_wide = |image: &&Arc<RenderImage>| {
            let (width, height) = sides(image);
            width.max(height) >= side
        };
        let held = self.sizes.iter().find(as_wide).or(self.sizes.last())?;
        let (width, height) = sides(held);
        let pixels = image::RgbaImage::from_raw(width, height, held.as_bytes()?.to_vec())?;
        let fitted =
            image::DynamicImage::from(bgra(pixels)).resize(side, side, FilterType::Triangle);
        let mut square = image::RgbaImage::new(side, side);
        let [x, y] = [fitted.width(), fitted.height()].map(|length| i64::from(side - length) / 2);
        image::imageops::replace(&mut square, &fitted.into_rgba8(), x, y);
        if square.pixels().all(|pixel| pixel.0[3] == 0) {
            return None;
        }
        let mut png = Vec::new();
        let written = square.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png);
        written.ok().map(|()| STANDARD.encode(png))
    }

    pub(crate) fn let_go(self, cx: &mut App) {
        cx.defer(move |cx| {
            for image in self.sizes.iter() {
                cx.drop_image(image.clone(), None);
            }
        });
    }

    pub fn disc(&self, side: Pixels) -> AnyElement {
        let picture = self.clone();
        let painted = canvas(
            |_, _, _| (),
            move |at, (), window, _| {
                let round = Corners::all(at.size.width / 2.);
                picture.paint(at, &ObjectFit::Cover, round, window)
            },
        );
        painted
            .moving_along()
            .size(side)
            .flex_none()
            .into_any_element()
    }

    pub(super) fn paint(
        &self,
        within: Bounds<Pixels>,
        fit: &ObjectFit,
        corners: Corners<Pixels>,
        window: &mut Window,
    ) {
        let scale = window.scale_factor();
        let as_fine_as_drawn = |image: &&Arc<RenderImage>| {
            let drawn = fit.get_bounds(within, image.size()).size.width;
            u32::from(image.size().width) as f32 >= f32::from(drawn) * scale
        };
        let nearest = self.sizes.iter().find(as_fine_as_drawn);
        let Some(image) = nearest.or(self.sizes.last()).cloned() else {
            return;
        };
        let at = fit.get_bounds(within, image.size());
        if let Err(error) = window.paint_image(within, at, corners, image, false) {
            tracing::warn!(target: "ducktape::app", reason = "kept_picture_undrawn", %error, "a kept picture was not drawn");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{
        Context, ParentElement as _, Render, TestAppContext, VisualTestContext, div, px, size,
    };

    #[test]
    fn a_picture_is_held_still_at_each_size_and_what_is_no_picture_is_none() {
        let logo = KeptPicture::of_shade(7);
        let sides: Vec<u32> = (logo.sizes.iter())
            .map(|image| {
                assert!(!image.moves());
                u32::from(image.size().width)
            })
            .collect();
        assert_eq!(sides, LOGO_SIDES);
        assert!(logo.squared(0).is_none());
        assert!(KeptPicture::decoded([0; 32], b"no picture", FACE_SIDES).is_none());
    }

    #[test]
    fn a_picture_of_any_shape_stands_whole_in_a_clear_square_in_its_own_colours() {
        for (width, height, clear) in [(8, 8, None), (8, 4, Some((45, 2))), (4, 8, Some((2, 45)))] {
            let drawn = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}"><path fill="#f05000" d="M0 0h{width}v{height}H0z"/></svg>"##
            );
            let picture = KeptPicture::decoded([1; 32], drawn.as_bytes(), LOGO_SIDES).unwrap();
            let png = STANDARD.decode(picture.squared(90).unwrap()).unwrap();
            let square = image::load_from_memory_with_format(&png, image::ImageFormat::Png);
            let square = square.unwrap().to_rgba8();
            assert_eq!(square.dimensions(), (90, 90));
            assert_eq!(square.get_pixel(45, 45).0, [0xf0, 0x50, 0, 0xff]);
            let corner = square.get_pixel(0, 0).0[3];
            assert_eq!(corner == 0, clear.is_some(), "{width}x{height}");
            if let Some((x, y)) = clear {
                assert_eq!(
                    square.get_pixel(x, y).0[3],
                    0,
                    "{width}x{height} is squeezed"
                );
            }
        }
    }

    #[test]
    fn a_wholly_transparent_picture_gives_the_system_nothing_to_draw() {
        let clear = br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"/>"#;
        let picture = KeptPicture::decoded([1; 32], clear, LOGO_SIDES).unwrap();
        assert!(picture.squared(90).is_none());
    }

    struct Face(KeptPicture);

    impl Render for Face {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.0.disc(px(40.)))
        }
    }

    #[gpui_kit::test]
    fn a_face_fills_its_disc_unstretched_whatever_the_pictures_shape(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        for (width, height) in [(80, 80), (160, 80), (80, 160)] {
            let drawn = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}"><path d="M0 0h{width}v{height}H0z"/></svg>"##
            );
            let picture = KeptPicture::decoded([1; 32], drawn.as_bytes(), FACE_SIDES);
            let picture = picture.expect("a square is drawn");
            let (_, cx) = cx.add_window_view(|_, _| Face(picture));
            let cx: &mut VisualTestContext = cx;
            cx.update(|window, cx| {
                crate::render::draw_frame(window, cx);
                let scale = window.scale_factor();
                let [face] = &window.painted_images()[..] else {
                    panic!("one picture is drawn");
                };
                let seen = face.bounds.size.map(|side| px(side.as_f32() / scale));
                assert_eq!(seen, size(px(40.), px(40.)));
                assert_eq!(face.corner_radii.top_left.as_f32(), 20. * scale);
                let tile = face.tile.bounds.size.map(i32::from);
                assert_eq!(
                    tile.width, tile.height,
                    "{width}x{height} is cut, not squeezed"
                );
            });
        }
    }
}
