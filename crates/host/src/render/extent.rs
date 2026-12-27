//! How large a node's box is at most, as far as its style and the styles of the boxes around it say
//! before anything is laid out: a length is itself, and a share is that share of the box around it.
//! A picture is decoded for this box (`picture_resources::raster_fit`), so one that fills a small box
//! is as fine as one given the same length itself.

use super::*;
use gpui_kit::{DefiniteLength, Length, StyleRefinement};

/// Each side as far as the styles say one.
pub(super) type Extent = Size<Option<Pixels>>;

fn of(style: &StyleRefinement, around: Extent, rem_size: Pixels) -> Extent {
    let said = |length: DefiniteLength, around: Option<Pixels>| match length {
        DefiniteLength::Absolute(length) => Some(length.to_pixels(rem_size)),
        DefiniteLength::Fraction(share) => around.map(|around| around * share),
    };
    let may_grow = style.flex_grow.is_some_and(|share| share > 0.);
    let side = |length, least, around| {
        let Some(Length::Definite(length)) = length else {
            return None;
        };
        let side = said(length, around).filter(|_| !may_grow)?;
        match least {
            Some(Length::Definite(least)) => Some(side.max(said(least, around)?)),
            Some(Length::Auto) | None => Some(side),
        }
    };
    Extent {
        width: side(style.size.width, style.min_size.width, around.width),
        height: side(style.size.height, style.min_size.height, around.height),
    }
}

impl ViewTree {
    /// The box `node` is drawn in, in the one the walk stands in. Only a container lays out what it
    /// holds in its own box, so inside any other node a share is of a box no style names.
    pub(super) fn extent_of(&self, node: &wire::Node, rem_size: Pixels) -> Extent {
        match node {
            wire::Node::Container(view_wire::ContainerNode { style, .. })
            | wire::Node::Image { style, .. } => of(&self.own_style(*style), self.extent, rem_size),
            _ => Extent::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{relative, rems};

    const REM: Pixels = px(16.);

    fn within(around: Extent, mut element: gpui_kit::Div) -> Extent {
        of(element.style(), around, REM)
    }

    #[test]
    fn a_share_is_of_the_box_around_it() {
        let face = within(Extent::default(), div().size(rems(1.5)));
        assert_eq!(face, size(Some(px(24.)), Some(px(24.))));
        assert_eq!(within(face, div().size_full()), face);
        let half = within(face, div().w(relative(0.5)).h(px(8.)));
        assert_eq!(half, size(Some(px(12.)), Some(px(8.))));
    }

    #[test]
    fn a_side_no_style_says_is_none() {
        let around = within(Extent::default(), div().w(px(24.)));
        assert_eq!(around, size(Some(px(24.)), None));
        assert_eq!(within(around, div().size_full()), around);
        assert_eq!(within(around, div()), Extent::default());
    }

    #[test]
    fn a_box_that_may_be_larger_than_its_length_is_never_said_to_be_smaller() {
        let around = size(Some(px(100.)), None);
        let grows = div().size(px(24.)).flex_grow_1();
        assert_eq!(within(around, grows), Extent::default());
        let at_least = div().w(px(24.)).min_w(relative(0.5)).h(px(24.));
        let at_least = at_least.min_h(relative(0.5));
        assert_eq!(within(around, at_least), size(Some(px(50.)), None));
    }
}
