//! A dial's click as rows pass under a finger: a node the view marks `detent` ticks once as it
//! comes to stand across the top edge of what shows it, while a finger or its glide scrolls that.
use super::*;
use std::hash::{Hash, Hasher};
use view_wire::methods::Haptic;

impl ViewTree {
    pub(super) fn mark_detent(
        &self,
        element: Stateful<Div>,
        style: &gpui_kit::StyleRefinement,
        native_id: &ElementId,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        if !crate::contract::os().facts().touch_first {
            return element;
        }
        let mut key = std::hash::DefaultHasher::new();
        ("detent", cx.entity_id(), &self.authored_path, native_id).hash(&mut key);
        let key = ElementId::Integer(key.finish());
        let mark = canvas(
            move |bounds, window, _| {
                let edge = window.content_mask().bounds.top();
                let stands_across = bounds.top() < edge && edge < bounds.bottom();
                let stood_across = window.with_global_id(key, |id, window| {
                    window.with_element_state(id, |stood: Option<bool>, _| {
                        (stood.unwrap_or(false), stands_across)
                    })
                });
                let is_a_step = stands_across && !stood_across && window.is_scrolled_by_a_gesture();
                if is_a_step {
                    crate::haptics::play(Haptic::Tick);
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        element.child(super::layout::over_padding(&style.padding, mark))
    }
}
