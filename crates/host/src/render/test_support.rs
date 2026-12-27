//! The style table a test draws with, and frames as a view sends them: what
//! the renderer's own tests and the shells' tests build trees from
//! (feature `test-support`, on for every test build).

use super::*;
use std::cell::RefCell;

thread_local! {
    static STYLES: RefCell<(wire::Interner, wire::Styles)> = Default::default();
}

/// The id `style` has in this test's table, which holds it from here on.
pub trait TestStyle {
    fn wire(&self) -> view_wire::gpui::StyleRefinement;
}

impl TestStyle for gpui_kit::StyleRefinement {
    fn wire(&self) -> view_wire::gpui::StyleRefinement {
        super::gpui_of::from_app::style(self)
    }
}

impl TestStyle for view_wire::gpui::StyleRefinement {
    fn wire(&self) -> view_wire::gpui::StyleRefinement {
        self.clone()
    }
}

impl<T: TestStyle> TestStyle for &T {
    fn wire(&self) -> view_wire::gpui::StyleRefinement {
        (*self).wire()
    }
}

impl<T: TestStyle> TestStyle for &mut T {
    fn wire(&self) -> view_wire::gpui::StyleRefinement {
        (**self).wire()
    }
}

pub fn wire_style(style: impl TestStyle) -> wire::Style {
    wire::Style::new(&style.wire())
}

pub fn test_style(style: impl TestStyle) -> wire::StyleId {
    STYLES.with_borrow_mut(|(view, host)| {
        let id = view.intern(&style.wire());
        host.extend(view.unsent()).expect("a style the host takes");
        id
    })
}

/// The id of the style that sets nothing.
pub fn plain_style() -> wire::StyleId {
    test_style(gpui_kit::StyleRefinement::default())
}

/// This test's table, as far as it has named styles.
pub fn test_styles() -> wire::Styles {
    STYLES.with_borrow(|(_, host)| host.clone())
}

pub fn in_a_live_room() -> wire::Node {
    let track = wire::methods::LiveTrack {
        room: "lobby".into(),
        name: "18".into(),
    };
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("call".into())),
        style: test_style(gpui_kit::div().size_full().style().clone()),
        interactivity: Default::default(),
        children: vec![wire::Node::Remote {
            id: wire::ElementIdWire::Name("voice".into()),
            style: plain_style(),
            track,
            media: wire::RemoteMedia::Audio { output: None },
            on_state: None,
        }],
    })
}

/// `frame` as a view sends it: a whole one carries this test's table.
pub fn sent(mut frame: wire::Frame) -> wire::Frame {
    if frame.root.is_some() {
        let held = test_styles();
        frame.styles = (0..held.len() as u32)
            .map(|id| wire::Style::new(&held[wire::StyleId(id)]))
            .collect();
    }
    frame
}

/// A whole `frame` through the sanitizer, as the host takes one a view
/// sent.
pub fn sanitize_whole(frame: &mut wire::Frame) -> Result<wire::SanitizeReport, wire::Refused> {
    *frame = sent(std::mem::take(frame));
    wire::sanitize(frame, &mut wire::Styles::default())
}

/// Tooltip answers as a seat hands them to its tree: each with the table
/// of the frame it came in, here this test's.
pub fn answered(
    responses: impl IntoIterator<Item = wire::TooltipResponse>,
) -> Vec<(wire::TooltipResponse, wire::Styles)> {
    let responses: Vec<_> = responses.into_iter().collect();
    let styles = test_styles();
    responses
        .into_iter()
        .map(|response| (response, styles.clone()))
        .collect()
}

impl From<wire::Node> for Tree {
    fn from(root: wire::Node) -> Self {
        Self::of(root, test_styles())
    }
}

pub fn draw_frame(window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) {
    window.draw(cx).clear(cx);
}

pub fn refresh_and_draw(window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) {
    window.refresh();
    window.draw(cx).clear(cx);
}
