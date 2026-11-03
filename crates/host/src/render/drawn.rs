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
    host: Vec<Arc<kit::StyleRefinement>>,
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
        self.host = (0..)
            .map_while(|n| wire.get(wire::StyleId(u32::MAX - n)))
            .map(|style| Arc::new(drawn(style)))
            .collect();
        self.wire = wire;
    }

    pub fn share(&self, id: wire::StyleId) -> Arc<kit::StyleRefinement> {
        self.held
            .get(id.0 as usize)
            .or_else(|| self.host.get((u32::MAX - id.0) as usize))
            .expect("a sanitized tree names styles the table holds")
            .clone()
    }
}

impl std::ops::Index<wire::StyleId> for DrawnStyles {
    type Output = kit::StyleRefinement;

    fn index(&self, id: wire::StyleId) -> &kit::StyleRefinement {
        self.held
            .get(id.0 as usize)
            .or_else(|| self.host.get((u32::MAX - id.0) as usize))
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
