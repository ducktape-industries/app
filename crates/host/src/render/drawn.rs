//! A tree's style table as the app's gpui draws it: the view wire's table it follows, each
//! entry taken into gpui once when it arrived, and the faces the app draws in its place.

use super::gpui_of;
use gpui_kit as kit;
use std::sync::Arc;
use view_wire as wire;

#[derive(Clone, Debug, Default)]
pub struct DrawnStyles {
    wire: wire::Styles,
    held: Vec<Arc<kit::StyleRefinement>>,
}

impl DrawnStyles {
    pub fn new(wire: wire::Styles) -> Self {
        let mut drawn = Self::default();
        drawn.follow(wire);
        drawn
    }

    pub fn wire(&self) -> &wire::Styles {
        &self.wire
    }

    pub fn follow(&mut self, wire: wire::Styles) {
        if !wire.extends(&self.wire) {
            self.held.clear();
        }
        for index in self.held.len()..wire.len() {
            let style = wire
                .get(wire::StyleId(index as u32))
                .expect("the table holds every id below its length");
            self.held.push(Arc::new(drawn(style)));
        }
        self.wire = wire;
    }

    pub fn share(&self, id: wire::StyleId) -> Arc<kit::StyleRefinement> {
        self.held
            .get(id.0 as usize)
            .expect("a sanitized tree names styles the table holds")
            .clone()
    }

    pub fn hides(&self, node: &wire::Node) -> bool {
        let hidden = Some(kit::Visibility::Hidden);
        (node.style()).is_some_and(|style| self[style].visibility == hidden)
    }
}

impl std::ops::Index<wire::StyleId> for DrawnStyles {
    type Output = kit::StyleRefinement;

    fn index(&self, id: wire::StyleId) -> &kit::StyleRefinement {
        self.held
            .get(id.0 as usize)
            .expect("a sanitized tree names styles the table holds")
    }
}

fn drawn(style: &view_wire::gpui::StyleRefinement) -> kit::StyleRefinement {
    let mut drawn = gpui_of::style(style);
    if let Some(face) = drawn
        .text
        .font_family
        .as_ref()
        .map(crate::fonts::app_family)
    {
        drawn.text.font_family = Some(face);
    }
    drawn
}
