//! What is drawn after the view took it back: a node that fades, what a fold held, a sheet going
//! down. Each is kept as it was, and a list in it draws its rows from there.
use super::*;
use std::collections::HashSet;

/// A part of the tree as it was when the view took it back.
#[derive(Clone)]
pub(super) struct Copied {
    held: Arc<wire::Held>,
    path: AuthoredPath,
    typed: Typed,
}

/// What stood in each field that left with a frame, by its path then. The tree a view drew can be
/// behind on it, for a view hears of what is typed and need not draw it.
#[derive(Clone, Default)]
pub(super) struct Typed(std::rc::Rc<HashMap<AuthoredPath, super::inputs::Words>>);

impl Typed {
    /// Of the fields within `page`, by the paths they have in a tree that begins there, which cuts
    /// `above` names off each.
    pub(super) fn of_the_page(&self, page: &AuthoredPath, above: usize) -> Self {
        let within = self.0.iter().filter(|(path, _)| path.starts_with(page));
        let rooted = within.map(|(path, words)| (path[above..].to_vec(), words.clone()));
        Self(std::rc::Rc::new(rooted.collect()))
    }
}

impl Copied {
    /// `root`, which stood at `path`.
    pub(super) fn of(root: wire::Node, path: &AuthoredPath, typed: &Typed) -> Self {
        Self {
            held: Arc::new(wire::Held::new(root)),
            path: path.clone(),
            typed: typed.clone(),
        }
    }

    /// How many names of its path stand above it.
    fn above(&self) -> usize {
        self.path.len() - usize::from(self.root().identity().is_some())
    }

    pub(super) fn root(&self) -> &wire::Node {
        self.held.root()
    }
}

/// A list being drawn, for the rows gpui asks it for later: the path it stands at, and the copy it
/// stands in, if it is not the tree's.
pub(super) struct Listed {
    path: AuthoredPath,
    copied: Option<Copied>,
}

impl Listed {
    pub(super) fn tree(&self, tree: &ViewTree) -> Arc<wire::Held> {
        match &self.copied {
            Some(copied) => copied.held.clone(),
            None => tree.tree.clone(),
        }
    }

    pub(super) fn in_it<'a>(&self, tree: &'a wire::Held) -> Option<&'a wire::Node> {
        let above = self.copied.as_ref().map_or(0, Copied::above);
        tree.find(self.path.get(above..)?)
    }
}

impl ViewTree {
    /// What stands in the fields at `paths` that the frame drawn next has not.
    pub(super) fn typed_in_what_left(&self, paths: &HashSet<AuthoredPath>, cx: &App) -> Typed {
        let words = |path: &AuthoredPath| {
            let field = self.fields.get(path)?;
            let is_gone = !frame::is_a_field(self.tree.find(path));
            is_gone.then(|| (path.clone(), field.words(cx)))
        };
        Typed(std::rc::Rc::new(paths.iter().filter_map(words).collect()))
    }

    /// What stood at `path` in what is drawn now, where that left the view's tree.
    pub(super) fn words_left(&self, path: &AuthoredPath) -> Option<super::inputs::Words> {
        let typed = (self.copied.as_ref()).map_or(&self.typed, |copied| &copied.typed);
        typed.0.get(path).cloned()
    }

    pub(super) fn drawing_a_copy<R>(
        &mut self,
        copied: &Copied,
        lower: impl FnOnce(&mut Self) -> R,
    ) -> R {
        self.drawing_from(Some(copied.clone()), lower)
    }

    fn drawing_from<R>(&mut self, copied: Option<Copied>, lower: impl FnOnce(&mut Self) -> R) -> R {
        let path = copied.as_ref().map(|copied| copied.path.clone());
        self.copies.extend(path);
        let around = std::mem::replace(&mut self.copied, copied);
        let lowered = lower(self);
        self.copied = around;
        lowered
    }

    /// The copies drawn since the frame before, but for a sheet that still goes down.
    pub(super) fn copies_over(&mut self) -> Vec<AuthoredPath> {
        let leaving = self.leaving.as_ref().map(|leaving| &leaving.path);
        let is_over = |path: &AuthoredPath| Some(path) != leaving;
        self.copies.extract_if(is_over).collect()
    }

    /// Each path in one of `copies` that something is kept at: drawing a copy keeps what drawing
    /// the tree does, and no frame says of a copy that it went.
    pub(super) fn kept_within(&self, copies: &[AuthoredPath]) -> Vec<AuthoredPath> {
        if copies.is_empty() {
            return Vec::new();
        }
        let handles = self.focus_targets.keys().chain(self.fields.keys());
        let held = self.drags.keys().chain(self.sensors.keys());
        let layers = self.dialogs.keys().chain(self.sheets.keys());
        let kept = handles.chain(held).chain(layers);
        let kept = kept.chain(self.hearers.keys()).cloned();
        let is_within = |path: &AuthoredPath| copies.iter().any(|copy| path.starts_with(copy));
        let kept = kept.chain(self.scrollers());
        kept.filter(is_within).collect()
    }

    pub(super) fn listed(&self) -> Listed {
        Listed {
            path: self.authored_path.clone(),
            copied: self.copied.clone(),
        }
    }

    pub(super) fn drawn_in<R>(&mut self, listed: &Listed, lower: impl FnOnce(&mut Self) -> R) -> R {
        let path = std::mem::replace(&mut self.authored_path, listed.path.clone());
        let lowered = self.drawing_from(listed.copied.clone(), lower);
        self.authored_path = path;
        lowered
    }
}
