//! Calls: a camera, screen or microphone piece that publishes into a live track, and a remote piece
//! that plays one. `call/pieces.rs` keeps them and tells the view, `call/native.rs` and
//! `call/web.rs` encode and decode; a build without calls says so in the piece's place.
use super::*;

#[cfg(feature = "call")]
mod pieces;
#[cfg(all(feature = "call", not(feature = "browser")))]
#[path = "call/native.rs"]
mod system;
#[cfg(all(feature = "call", feature = "browser"))]
#[path = "call/web.rs"]
mod system;

#[cfg(feature = "call")]
pub(super) use pieces::Calls;

#[cfg(not(feature = "call"))]
#[derive(Default)]
pub(super) struct Calls;

#[cfg(not(feature = "call"))]
impl Calls {
    pub(super) fn retain(&mut self, _: &placed::Placed) {}

    pub(super) fn carries_what_is_sent(&mut self, _: &AuthoredPath, _: &AuthoredPath) {}

    pub(super) fn carries_who_is_heard(&mut self, _: &AuthoredPath, _: &AuthoredPath) {}

    pub(super) fn release(&mut self) {}

    #[cfg(test)]
    pub(super) fn opened(&self) -> usize {
        0
    }

    #[cfg(feature = "av")]
    pub(super) fn adorn(&self, _: &AuthoredPath, _: &mut wire::MediaState, _: Tongue) {}

    #[cfg(feature = "av")]
    pub(super) fn unpublish(&mut self, _: &AuthoredPath) {}
}

impl ViewTree {
    #[cfg(not(feature = "call"))]
    pub(super) fn voice(&self, _: &wire::methods::LiveTrack, _: &App) -> Option<moving::Voice> {
        None
    }

    pub(super) fn remote(&mut self, node: &wire::Node, cx: &mut Context<Self>) -> AnyElement {
        let wire::Node::Remote { id, style, .. } = node else {
            unreachable!()
        };
        let element = div()
            .refine_style(&self.style(*style))
            .id(native_id(id))
            .overflow_hidden();
        #[cfg(feature = "call")]
        let element = {
            let _ = cx;
            element.children(self.drawn_remote(node))
        };
        #[cfg(not(feature = "call"))]
        let element = element
            .flex()
            .items_center()
            .justify_center()
            .child(crate::locale::says(
                cx,
                "This build has no calls",
                "이 앱에는 통화 기능이 없습니다",
            ));
        element.into_any_element()
    }
}
