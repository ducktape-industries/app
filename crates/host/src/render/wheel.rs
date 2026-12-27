//! What a place has to say of a scroller that it is not. One turns a scroller it stands beside: the
//! gutter of a list's scroll bar, and a node that names its scroller (`Interactivity.scrolls`). It
//! offers that scroller for every wheel, swipe or drag over it, so a scroller inside the place goes
//! first and one around it goes last. The other leads a scroller that stands in it
//! (`Interactivity.leads`): a wheel or a trackpad that goes up over that one brings the start of the
//! place into sight first (`Window::lead_scroll`).
use super::*;
use gpui_base::ScrollbarHandle;
use gpui_kit::{DispatchPhase, Hitbox, HitboxBehavior, ScrollEvent, ScrollOffer, ScrollTargetId};

pub(super) fn offer(
    target: ScrollTargetId,
    top: Pixels,
    scroller: &dyn ScrollbarHandle,
) -> ScrollOffer {
    let reach = scroller.content_size().height - scroller.viewport_bounds().size.height;
    ScrollOffer {
        target,
        top,
        scrolls_x: false,
        scrolls_y: true,
        offset: scroller.offset(),
        max: point(px(0.), reach.max(px(0.))),
        restrict_to_axis: true,
        concurrent: false,
        pans: false,
        first_rest: px(0.),
        grows: false,
    }
}

/// Fills what it is a child of. `offered` is asked as each event comes, for where the scroller
/// stands by then, and told where the place begins.
pub(super) fn turns(
    offered: impl Fn(Pixels, &App) -> Option<ScrollOffer> + 'static,
) -> impl IntoElement {
    over(move |hitbox, window, cx| {
        let bounds = window.hitbox_bounds(hitbox.id);
        if let Some(offer) = bounds.and_then(|bounds| offered(bounds.top(), cx)) {
            window.offer_scroll(offer);
        }
    })
}

/// Fills what it is a child of, which leads the scroller that `led` names as each event comes.
pub(super) fn leads(led: impl Fn(&App) -> Option<ScrollTargetId> + 'static) -> impl IntoElement {
    over(move |hitbox, window, cx| {
        if let Some(target) = led(cx) {
            window.lead_scroll(hitbox.id, target);
        }
    })
}

/// Fills what it is a child of, and hears each scroll over it before any scroller moves.
fn over(hears: impl Fn(&Hitbox, &mut Window, &mut App) + 'static) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            window.on_mouse_event(move |_: &ScrollEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture && hitbox.should_handle_scroll(window) {
                    hears(&hitbox, window, cx);
                }
            });
        },
    )
    .moving_along()
    .showing(gpui_kit::Shows::Nothing)
    .absolute()
    .inset_0()
}

impl ViewTree {
    /// Over the node being drawn, which turns the scroller it names.
    pub(super) fn turns_named(
        &self,
        named: &wire::ElementIdWire,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let (tree, named) = (cx.entity().downgrade(), named.clone());
        let near = self.authored_path.clone();
        turns(move |top, cx| tree.upgrade()?.read(cx).offer_of(&named, &near, top))
    }

    /// Over the node being drawn, which leads the scroller it names.
    pub(super) fn leads_named(
        &self,
        named: &wire::ElementIdWire,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let (tree, named) = (cx.entity().downgrade(), named.clone());
        let near = self.authored_path.clone();
        leads(move |cx| tree.upgrade()?.read(cx).target_named(&named, &near))
    }

    fn offer_of(
        &self,
        named: &wire::ElementIdWire,
        near: &[wire::ElementIdWire],
        top: Pixels,
    ) -> Option<ScrollOffer> {
        let (path, scroller) = self.scroller_named(named, near)?;
        let first_rest = (self.scrolls.get(path)).map_or(px(0.), |it| it.stays.first_rest());
        Some(ScrollOffer {
            first_rest,
            ..offer(self.target_at(path)?, top, scroller)
        })
    }

    fn target_named(
        &self,
        named: &wire::ElementIdWire,
        near: &[wire::ElementIdWire],
    ) -> Option<ScrollTargetId> {
        let (path, _) = self.scroller_named(named, near)?;
        self.target_at(path)
    }

    fn target_at(&self, path: &[wire::ElementIdWire]) -> Option<ScrollTargetId> {
        let rows = self.variable_lists.get(path);
        let even_rows = self.uniform_lists.get(path);
        let container = self.scrolls.get(path);
        (rows.map(|list| list.state.scroll_target()))
            .or_else(|| even_rows.map(|list| list.scroll.scroll_target()))
            .or_else(|| container.map(|it| it.handle.scroll_target()))
    }
}
