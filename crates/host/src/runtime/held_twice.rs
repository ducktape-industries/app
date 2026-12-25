//! The tree a view drew, held twice: a frame's patches go into the one nobody draws, which the
//! screen is handed for the other. A frame costs what it moved, however large the tree is.

use super::wire;
use std::sync::Arc;
use wire::{Held, Moved, Patch, Refused, SanitizeReport};

/// The tree as the newest frame left it, and the one it left behind.
#[derive(Default)]
pub struct HeldTwice {
    now: Option<Arc<Held>>,
    behind: Option<Behind>,
}

/// The tree before the newest frame, and the patches that bring it to that frame.
struct Behind {
    tree: Arc<Held>,
    patches: Vec<Patch>,
}

impl HeldTwice {
    pub fn now(&self) -> Option<&Arc<Held>> {
        self.now.as_ref()
    }

    /// Takes a tree that arrives whole.
    pub fn put(&mut self, root: wire::Node) -> Moved {
        self.behind = None;
        let now = Held::new(root);
        let moved = (self.now.as_deref()).map(|before| Moved::between(before, &now));
        self.now = Some(Arc::new(now));
        moved.unwrap_or_default()
    }

    /// Takes a frame's patches. Refused, the tree stays as it was. The tree before is copied
    /// only while something still draws the one the patches would go into.
    pub fn patch(
        &mut self,
        patches: Vec<Patch>,
        styles: &wire::Styles,
    ) -> Result<(Moved, SanitizeReport), Refused> {
        let now = self.now.as_ref().ok_or("no tree to patch")?;
        let undrawn = self.behind.take().and_then(|behind| {
            let tree = Arc::try_unwrap(behind.tree).ok()?;
            Some((tree, behind.patches))
        });
        let tree = match undrawn {
            Some((tree, missed)) => tree.apply(missed, styles)?.0,
            None => Held::clone(now),
        };
        let (tree, moved, cuts) = tree.apply(patches.clone(), styles)?;
        let before = self.now.replace(Arc::new(tree));
        self.behind = before.map(|tree| Behind { tree, patches });
        Ok((moved, cuts))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(words: &str) -> wire::Node {
        wire::Node::Text(wire::TextNode {
            id: None,
            style: crate::render::plain_style(),
            content: words.into(),
            transform: None,
        })
    }

    fn page(words: &[&str]) -> wire::Node {
        wire::Node::Container(wire::ContainerNode {
            id: None,
            style: crate::render::plain_style(),
            interactivity: None,
            children: words.iter().copied().map(text).collect(),
        })
    }

    fn says(row: u32, words: &str) -> Vec<Patch> {
        vec![Patch::Props {
            path: vec![row],
            node: text(words),
        }]
    }

    #[test]
    fn a_frame_goes_into_the_tree_nobody_draws() {
        let mut tree = HeldTwice::default();
        tree.put(page(&["one", "two"]));
        let styles = crate::render::test_styles();
        let first = Arc::as_ptr(tree.now().unwrap());
        tree.patch(says(0, "one!"), &styles).unwrap();
        let second = Arc::as_ptr(tree.now().unwrap());
        assert_ne!(first, second, "the screen may still draw the first");

        tree.patch(says(1, "two!"), &styles).unwrap();
        assert_eq!(tree.now().unwrap().root(), &page(&["one!", "two!"]));
        let drawn = tree.now().unwrap().clone();
        for words in ["a", "b", "c"] {
            tree.patch(says(0, words), &styles).unwrap();
            assert_eq!(tree.now().unwrap().root(), &page(&[words, "two!"]));
        }
        assert_eq!(drawn.root(), &page(&["one!", "two!"]), "drawn as it was");
    }

    #[test]
    fn a_refused_frame_leaves_the_tree_and_the_next_one_goes_on_from_it() {
        let mut tree = HeldTwice::default();
        tree.put(page(&["one", "two"]));
        let styles = crate::render::test_styles();
        tree.patch(says(0, "one!"), &styles).unwrap();
        assert!(tree.patch(says(7, "nowhere"), &styles).is_err());
        assert_eq!(tree.now().unwrap().root(), &page(&["one!", "two"]));
        tree.patch(says(1, "two!"), &styles).unwrap();
        assert_eq!(tree.now().unwrap().root(), &page(&["one!", "two!"]));
    }
}
