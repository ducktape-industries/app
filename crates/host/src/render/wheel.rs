//! A place that turns a scroller it stands beside: the gutter of a list's scroll bar, and a node that
//! names its scroller (`Interactivity.scrolls`). It offers that scroller for every wheel, swipe or
//! drag over it, so a scroller inside the place goes first and one around it goes last.
use super::*;
use gpui_base::ScrollbarHandle;
use gpui_kit::{DispatchPhase, HitboxBehavior, ScrollEvent, ScrollOffer, ScrollTargetId};

pub(super) fn offer(target: ScrollTargetId, scroller: &dyn ScrollbarHandle) -> ScrollOffer {
    let reach = scroller.content_size().height - scroller.viewport_bounds().size.height;
    ScrollOffer {
        target,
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
/// stands by then.
pub(super) fn turns(offered: impl Fn(&App) -> Option<ScrollOffer> + 'static) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            window.on_mouse_event(move |_: &ScrollEvent, phase, window, cx| {
                let is_over =
                    phase == DispatchPhase::Capture && hitbox.should_handle_scroll(window);
                if let Some(offer) = is_over.then(|| offered(cx)).flatten() {
                    window.offer_scroll(offer);
                }
            });
        },
    )
    .moving_along()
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
        turns(move |cx| tree.upgrade()?.read(cx).offer_of(&named, &near))
    }

    fn offer_of(
        &self,
        named: &wire::ElementIdWire,
        near: &[wire::ElementIdWire],
    ) -> Option<ScrollOffer> {
        let (path, scroller) = self.scroller_named(named, near)?;
        let rows = self.variable_lists.get(path);
        let even_rows = self.uniform_lists.get(path);
        let container = self.scrolls.get(path);
        let target = (rows.map(|list| list.state.scroll_target()))
            .or_else(|| even_rows.map(|list| list.scroll.scroll_target()))
            .or_else(|| container.map(|it| it.handle.scroll_target()))?;
        Some(ScrollOffer {
            first_rest: container.map_or(px(0.), |it| it.stays.first_rest()),
            ..offer(target, scroller)
        })
    }
}
