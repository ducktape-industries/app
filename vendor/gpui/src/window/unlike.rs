//! What tells a test whether a window of which parts were drawn alone is as one drawn whole.

use super::Window;
use crate::{App, Bounds, Primitive, PrimitiveBatch, ScaledPixels, Scene};
use std::collections::HashMap;

/// A window as it stands: what it shows from the back to the front, and what else it was drawn as.
struct AsDrawn {
    shown: Vec<(String, Bounds<ScaledPixels>)>,
    /// The boxes a pointer meets, from the back to the front.
    met: Vec<String>,
    /// What a reader is told of it.
    told: Vec<String>,
    counts: [(&'static str, usize); 7],
}

impl AsDrawn {
    fn unlike(&self, whole: &Self) -> Vec<String> {
        let mut unlike = Vec::new();
        let mut places: HashMap<&str, Vec<usize>> = HashMap::default();
        for (at, (primitive, _)) in whole.shown.iter().enumerate().rev() {
            places.entry(primitive).or_default().push(at);
        }
        let mut stood = Vec::new();
        for (primitive, painted) in &self.shown {
            match places.get_mut(primitive.as_str()).and_then(Vec::pop) {
                Some(at) => stood.push((at, primitive, painted)),
                None => unlike.push(format!("shows what a whole draw does not: {primitive}")),
            }
        }
        let left = places.into_iter().filter(|(_, left)| !left.is_empty());
        unlike.extend(left.map(|(primitive, _)| format!("does not show {primitive}")));
        for (nth, (at, primitive, painted)) in stood.iter().enumerate() {
            let above = (stood[nth + 1..].iter())
                .filter(|(other, _, over)| other < at && over.intersects(painted));
            unlike.extend(above.map(|(_, over, _)| format!("shows {over} over {primitive}")));
        }
        let same = self.met.iter().zip(&whole.met).take_while(|(a, b)| a == b);
        let same = same.count();
        if self.met != whole.met {
            unlike.push(format!(
                "{same} boxes a pointer meets are the same, then {:?}, not {:?}",
                &self.met[same..],
                &whole.met[same..]
            ));
        }
        let is_told = |told: &&String| !whole.told.contains(told);
        let told = self.told.iter().filter(is_told);
        unlike.extend(told.map(|told| format!("tells what a whole draw does not: {told}")));
        let is_told = |told: &&String| !self.told.contains(told);
        let told = whole.told.iter().filter(is_told);
        unlike.extend(told.map(|told| format!("does not tell {told}")));
        let counts = self.counts.iter().zip(&whole.counts);
        unlike.extend(
            counts
                .filter(|(alone, whole)| alone != whole)
                .map(|(alone, whole)| format!("holds {alone:?}, not {whole:?}")),
        );
        unlike
    }
}

fn shown(scene: &Scene) -> Vec<(String, Bounds<ScaledPixels>)> {
    let primitives = scene.batches().flat_map(|batch| -> Vec<Primitive> {
        match batch {
            PrimitiveBatch::Shadows(range) => {
                (scene.shadows[range].iter().copied().map(Primitive::Shadow)).collect()
            }
            PrimitiveBatch::Quads(range) => {
                (scene.quads[range].iter().copied().map(Primitive::Quad)).collect()
            }
            PrimitiveBatch::Paths(range) => {
                (scene.paths[range].iter().cloned().map(Primitive::Path)).collect()
            }
            PrimitiveBatch::Underlines(range) => (scene.underlines[range]
                .iter()
                .copied()
                .map(Primitive::Underline))
            .collect(),
            PrimitiveBatch::MonochromeSprites { range, .. } => scene.monochrome_sprites[range]
                .iter()
                .copied()
                .map(Primitive::MonochromeSprite)
                .collect(),
            PrimitiveBatch::SubpixelSprites { range, .. } => scene.subpixel_sprites[range]
                .iter()
                .copied()
                .map(Primitive::SubpixelSprite)
                .collect(),
            PrimitiveBatch::PolychromeSprites { range, .. } => scene.polychrome_sprites[range]
                .iter()
                .copied()
                .map(Primitive::PolychromeSprite)
                .collect(),
            PrimitiveBatch::Surfaces(range) => (scene.surfaces[range]
                .iter()
                .cloned()
                .map(Primitive::Surface))
            .collect(),
            PrimitiveBatch::NativeViews(range) => (scene.native_views[range]
                .iter()
                .copied()
                .map(Primitive::NativeView))
            .collect(),
        }
    });
    primitives
        .map(|mut primitive| {
            let painted = primitive.painted_bounds();
            let shown = painted.intersect(&primitive.content_mask().bounds);
            primitive.content_mask_mut().bounds = shown;
            (without_order(format!("{primitive:?}")), shown)
        })
        .collect()
}

/// What was drawn first differs between a part and the window, and says nothing by itself.
fn without_order(primitive: String) -> String {
    let Some((before, after)) = primitive.split_once("order: ") else {
        return primitive;
    };
    let after = after.trim_start_matches(|digit: char| digit.is_ascii_digit());
    format!("{before}{after}")
}

impl Window {
    fn as_drawn(&mut self) -> AsDrawn {
        self.rendered_frame.scene.settle();
        let frame = &self.rendered_frame;
        let met = frame.hitboxes.iter().map(|hitbox| {
            let bounds = hitbox.bounds;
            let met = bounds.intersect(&hitbox.content_mask.bounds);
            let met = Some(met).filter(|met| !met.is_empty());
            let bounds = Some(bounds).filter(|bounds| !bounds.is_empty());
            format!("{bounds:?}, met in {met:?}, {:?}", hitbox.behavior)
        });
        AsDrawn {
            shown: shown(&frame.scene),
            met: met.collect(),
            told: self.a11y.told(&frame.hitboxes),
            counts: [
                ("element states", self.element_states.len()),
                ("mouse listeners", frame.mouse_listeners.len()),
                ("nodes", frame.dispatch_tree.len()),
                ("input handlers", frame.input_handlers.len()),
                ("cursors", frame.cursor_styles.len()),
                ("pictures", frame.painted_images.len()),
                ("window controls", frame.window_control_hitboxes.len()),
            ],
        }
    }

    /// What the window has other than when all of it is drawn at this moment, which it then is.
    pub fn unlike_drawn_whole(&mut self, cx: &mut App) -> Vec<String> {
        let alone = self.as_drawn();
        self.refresh();
        self.draw(cx).clear(cx);
        alone.unlike(&self.as_drawn())
    }
}
