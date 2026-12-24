//! A network's own logo, held decoded at each size the app draws one in, so it is there in the frame that asks for it:
//! in the network's place, in the middle of a screen that waits, and on its way between the two (`opening.rs`).
use super::app_mark::paint_mark;
use super::picture_resources::decode_sides;
use crate::memory::{Gauge, Group};
use gpui_kit::{
    AnyElement, App, Bounds, Corners, Div, IntoElement, ObjectFit, ParentElement as _, Pixels,
    RenderImage, Styled, Window, canvas, div,
};
use std::sync::Arc;

const SIDES: [u32; 4] = [64, 128, 256, 512];

/// A network's logo by the digest its profile names; still, whatever file it came from.
#[derive(Clone)]
pub struct NetworkMark {
    digest: [u8; 32],
    sizes: [Arc<RenderImage>; SIDES.len()],
    _held: Arc<Gauge>,
}

impl PartialEq for NetworkMark {
    fn eq(&self, other: &Self) -> bool {
        self.digest == other.digest
    }
}

impl Eq for NetworkMark {}

impl std::fmt::Debug for NetworkMark {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let digest = noded_client::hex::hex_encode(&self.digest);
        f.debug_tuple("NetworkMark").field(&digest).finish()
    }
}

/// What a network wears wherever the app draws it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Worn {
    /// No logo is known of it: the app's mark over a window or in its middle, a letter in its place.
    #[default]
    Nothing,
    /// The logo this device kept of it, still being read: nothing is drawn.
    Unread,
    /// Its own logo.
    Logo(NetworkMark),
}

impl Worn {
    pub(super) fn paint(&self, within: Bounds<Pixels>, drawn_out: f32, window: &mut Window) {
        match self {
            Self::Nothing => paint_mark(within, drawn_out, window),
            Self::Unread => {}
            Self::Logo(logo) => logo.paint(within, window),
        }
    }
}

impl NetworkMark {
    pub(crate) fn decoded(digest: [u8; 32], bytes: &[u8]) -> Option<Self> {
        let sizes = decode_sides(bytes, SIDES)?.map(Arc::new);
        let pixels = (sizes.iter()).filter_map(|image| image.as_bytes(0));
        let name = format!(
            "network logo {}",
            noded_client::hex::hex_encode(&digest[..4])
        );
        let held = crate::memory::track(Group::Rasters, name, None);
        held.set(pixels.map(|pixels| pixels.len() as u64).sum(), None);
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
        Self::decoded([shade; 32], square.as_bytes()).expect("a square is drawn")
    }

    pub(crate) fn digest(&self) -> [u8; 32] {
        self.digest
    }

    pub(crate) fn let_go(self, cx: &mut App) {
        cx.defer(move |cx| {
            for image in self.sizes {
                cx.drop_image(image, None);
            }
        });
    }

    fn paint(&self, within: Bounds<Pixels>, window: &mut Window) {
        let drawn = f32::from(within.size.width) * window.scale_factor();
        let nearest = SIDES.iter().position(|side| *side as f32 >= drawn);
        let image = self.sizes[nearest.unwrap_or(SIDES.len() - 1)].clone();
        let at = ObjectFit::Contain.get_bounds(within, image.size(0));
        if let Err(error) = window.paint_image(at, at, Corners::default(), image, 0, false) {
            tracing::warn!(target: "ducktape::app", reason = "network_mark_undrawn", %error, "a network's logo was not drawn");
        }
    }
}

pub fn network_mark(worn: &Worn, size: Pixels, initial: impl IntoElement + Styled) -> AnyElement {
    if *worn == Worn::Nothing {
        return initial
            .size(size)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .into_any_element();
    }
    worn_mark(worn.clone(), size).into_any_element()
}

pub(super) fn worn_mark(worn: Worn, side: Pixels) -> Div {
    let painted = canvas(
        |_, _, _| (),
        move |at, (), window, _| worn.paint(at, 1., window),
    );
    div().size(side).flex_none().child(painted.size_full())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{
        Context, InteractiveElement as _, Render, TestAppContext, VisualTestContext, px, size,
    };

    struct Tile(Worn);

    impl Render for Tile {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let letter = div().debug_selector(|| "initial".to_owned()).child("N");
            network_mark(&self.0, px(32.), letter)
        }
    }

    #[gpui_kit::test]
    fn a_logo_is_drawn_in_the_frame_that_asks_for_it_and_a_letter_only_where_there_is_none(
        cx: &mut TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        let (tile, cx) = cx.add_window_view(|_, _| Tile(Worn::Nothing));
        let slot = size(px(32.), px(32.));
        let shows = |worn: Worn, cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                tile.update(cx, |tile, cx| {
                    tile.0 = worn;
                    cx.notify();
                });
                crate::render::draw_frame(window, cx);
                window.painted_images().len()
            })
        };
        assert_eq!(shows(Worn::Nothing, cx), 0);
        assert_eq!(cx.debug_bounds("initial").map(|at| at.size), Some(slot));
        let logos = [1, 2].map(|shade| (Worn::Logo(NetworkMark::of_shade(shade)), 1));
        for (worn, pictures) in [(Worn::Unread, 0)].into_iter().chain(logos) {
            assert_eq!(shows(worn, cx), pictures);
            assert_eq!(cx.debug_bounds("initial"), None);
        }
        assert_eq!(shows(Worn::Nothing, cx), 0);
        assert!(cx.debug_bounds("initial").is_some());
    }

    #[test]
    fn a_logo_is_held_still_at_each_size_and_what_is_no_picture_is_none() {
        let logo = NetworkMark::of_shade(7);
        let sides = logo.sizes.each_ref().map(|image| {
            assert_eq!(image.frame_count(), 1);
            u32::from(image.size(0).width)
        });
        assert_eq!(sides, SIDES);
        assert!(NetworkMark::decoded([0; 32], b"no picture").is_none());
    }
}
