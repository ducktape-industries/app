//! What is drawn after the view took it back: a node that fades, what a fold held, a sheet going
//! down. Each is kept as it was, a list in it draws its rows from there, and each scroller in it
//! goes on where it stood: the tree gives it to the copy as it lets go of it.
use super::*;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

/// A part of the tree as it was when the view took it back, for as long as it is drawn.
#[derive(Clone)]
pub(super) struct Copied {
    held: Arc<wire::Held>,
    path: AuthoredPath,
    typed: Typed,
    scrollers: Rc<RefCell<Scrollers>>,
}

/// Scrollers by the path each stands at, a list with what it is laid out from.
#[derive(Default)]
pub(super) struct Scrollers {
    pub(super) scrolls: HashMap<AuthoredPath, super::layout::Scroller>,
    pub(super) uniform_lists: HashMap<AuthoredPath, super::uniform::UniformListHostState>,
    pub(super) variable_lists: HashMap<AuthoredPath, super::variable_list::VariableList>,
}

impl Scrollers {
    /// Those `tree` holds within `path`, which it holds no more.
    fn taken_from(tree: &mut ViewTree, path: &AuthoredPath) -> Self {
        let is_within = |at: &AuthoredPath| at.starts_with(path);
        Self {
            scrolls: (tree.scrolls.extract_if(|at, _| is_within(at))).collect(),
            uniform_lists: (tree.uniform_lists.extract_if(|at, _| is_within(at))).collect(),
            variable_lists: (tree.variable_lists.extract_if(|at, _| is_within(at))).collect(),
        }
    }

    fn go_to(self, tree: &mut ViewTree) {
        tree.scrolls.extend(self.scrolls);
        tree.uniform_lists.extend(self.uniform_lists);
        tree.variable_lists.extend(self.variable_lists);
    }
}

/// What stood in each field that left with a frame, by its path then. The tree a view drew can be
/// behind on it, for a view hears of what is typed and need not draw it.
#[derive(Clone, Default)]
pub(super) struct Typed(Rc<HashMap<AuthoredPath, super::inputs::Words>>);

impl Typed {
    /// Of the fields within `page`, by the paths they have in a tree that begins there, which cuts
    /// `above` names off each.
    pub(super) fn of_the_page(&self, page: &AuthoredPath, above: usize) -> Self {
        let within = self.0.iter().filter(|(path, _)| path.starts_with(page));
        let rooted = within.map(|(path, words)| (path[above..].to_vec(), words.clone()));
        Self(Rc::new(rooted.collect()))
    }
}

impl Copied {
    /// `root`, which stood at `path`.
    pub(super) fn of(root: wire::Node, path: &AuthoredPath, typed: &Typed) -> Self {
        Self {
            held: Arc::new(wire::Held::new(root)),
            path: path.clone(),
            typed: typed.clone(),
            scrollers: Rc::default(),
        }
    }

    /// Takes those of `let_go` that stood in it.
    fn takes(&self, let_go: &mut Scrollers) {
        let stood_in_it = |path: &AuthoredPath| {
            let within = path.starts_with(&self.path).then(|| &path[self.above()..]);
            within.is_some_and(|within| self.held.find(within).is_some())
        };
        let Scrollers {
            scrolls,
            uniform_lists,
            variable_lists,
        } = let_go;
        let mut own = self.scrollers.borrow_mut();
        own.scrolls
            .extend(scrolls.extract_if(|path, _| stood_in_it(path)));
        own.uniform_lists
            .extend(uniform_lists.extract_if(|path, _| stood_in_it(path)));
        own.variable_lists
            .extend(variable_lists.extract_if(|path, _| stood_in_it(path)));
    }

    fn is(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.scrollers, &other.scrollers)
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
        Typed(Rc::new(paths.iter().filter_map(words).collect()))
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
        let around = std::mem::replace(&mut self.copied, copied.clone());
        let is_drawn_already = |copied: &Copied| around.as_ref().is_some_and(|it| it.is(copied));
        let lowered = match copied.filter(|copied| !is_drawn_already(copied)) {
            Some(copied) => self.with_the_scrollers_of(&copied, lower),
            None => lower(self),
        };
        self.copied = around;
        lowered
    }

    /// Lowers with the scrollers of `copied` in the place of those the tree holds there, which may
    /// be of a node that came since.
    fn with_the_scrollers_of<R>(
        &mut self,
        copied: &Copied,
        lower: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let of_the_tree = Scrollers::taken_from(self, &copied.path);
        copied.scrollers.take().go_to(self);
        let lowered = lower(self);
        *copied.scrollers.borrow_mut() = Scrollers::taken_from(self, &copied.path);
        of_the_tree.go_to(self);
        lowered
    }

    /// Gives each scroller the tree let go of to the copy that draws it on, the last to leave first.
    pub(super) fn copies_take(&self, mut let_go: Scrollers) {
        let sheet = self.leaving.iter().map(|leaving| &leaving.copied);
        for copied in sheet.chain(self.motions.copies()) {
            copied.takes(&mut let_go);
        }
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
