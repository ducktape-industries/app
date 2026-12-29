//! What lies over all of a view's screen: a sheet or a dialog of its own, or of a frame drawn in its layer.
//! A shell that keeps something over every screen goes by it, for a person can't tell the view's sheet
//! from the shell's own.
use super::*;
use gpui_kit::EntityId;

impl ViewTree {
    pub fn is_covered(&self, cx: &App) -> bool {
        let covers = |frame: &Entity<ViewTree>| {
            let frame = frame.read(cx);
            frame.lent.is_some() && frame.is_covered(cx)
        };
        self.index.is_covered() || self.drawn_frame_trees(cx).iter().any(covers)
    }

    /// `view` draws by whether this one is covered, and is drawn again as that changes.
    pub fn tell_of_cover(&self, view: EntityId, cx: &App) {
        if let Some(layer) = self.over_the_tree() {
            layer.tells_of_cover(view);
        }
        self.was_covered.set(self.is_covered(cx));
    }

    pub(super) fn tell_cover(&self, cx: &mut Context<Self>) {
        let is_covered = self.is_covered(cx);
        if self.was_covered.replace(is_covered) == is_covered {
            return;
        }
        let layer = self.over_the_tree();
        if let Some(view) = layer.and_then(|layer| layer.told_of_cover()) {
            App::notify(cx, view);
        }
    }
}
