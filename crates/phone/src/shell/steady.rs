//! A control of a scrolled page stays at its height on the screen while the letters around it change size, so the
//! next press at the same place meets it again. What is drawn right before the page scrolls it once all is laid
//! out and before any of it is placed, so no frame shows the control anywhere else.
use super::look::Letters;
use gpui_kit::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Pixels, ScrollHandle, Styled as _, Window, canvas,
};
use std::cell::RefCell;
use std::rc::Rc;

/// Where the control stands, kept by the screen that draws it: as it is reckoned, not as the pixels
/// round it, since what each step rounds would add up over many.
#[derive(Clone, Default)]
pub(super) struct Steady(Rc<RefCell<Stood>>);

#[derive(Default)]
struct Stood {
    laid_out_in_this_frame: Option<LayoutId>,
    middle: Option<(Letters, Pixels)>,
}

impl Steady {
    pub(super) fn keeps(&self, control: impl IntoElement) -> Kept {
        Kept {
            drawn: control.into_any_element(),
            steady: self.clone(),
        }
    }

    pub(super) fn drawn_right_before_the_page(
        &self,
        scroll: &ScrollHandle,
        letters: Letters,
    ) -> impl IntoElement + use<> {
        let (steady, scroll) = (self.clone(), scroll.clone());
        let once_all_is_laid_out = canvas(
            move |_, window, _| steady.scrolls_the_control_back(&scroll, letters, window),
            |_, _, _, _| {},
        );
        once_all_is_laid_out.absolute().size_0()
    }

    fn scrolls_the_control_back(
        &self,
        scroll: &ScrollHandle,
        letters: Letters,
        window: &mut Window,
    ) {
        let mut stood = self.0.borrow_mut();
        let Some(laid_out) = stood.laid_out_in_this_frame.take() else {
            return;
        };
        let mut offset = scroll.offset();
        let stands_at = window.layout_bounds(laid_out).center().y + offset.y;
        let seen = scroll.bounds();
        let was_in_sight = |stood_at: &Pixels| (seen.top()..seen.bottom()).contains(stood_at);
        let in_other_letters = (stood.middle).filter(|(drawn_in, _)| *drawn_in != letters);
        let stays_at = in_other_letters
            .map(|(_, stood_at)| stood_at)
            .filter(was_in_sight);
        if let Some(stays_at) = stays_at {
            offset.y += stays_at - stands_at;
            scroll.set_offset(offset);
        }
        stood.middle = Some((letters, stays_at.unwrap_or(stands_at)));
    }
}

/// The control, which tells its [`Steady`] what each frame lays it out as.
pub(super) struct Kept {
    drawn: AnyElement,
    steady: Steady,
}

impl Element for Kept {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let laid_out = self.drawn.request_layout(window, cx);
        self.steady.0.borrow_mut().laid_out_in_this_frame = Some(laid_out);
        (laid_out, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.drawn.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.drawn.paint(window, cx);
    }
}
