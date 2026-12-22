//! The pieces the tree now shown places that open a device, a track, a file or a page: drawing
//! opens one only where it is placed here, so a copy of the tree (a page moving away, a node
//! fading out) draws each one's box empty.
use super::*;

/// What a piece opens.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Opens {
    /// a camera, a screen or a microphone
    Device,
    Remote,
    Video,
    /// a web page, or the artifact it shows
    Page(Option<String>),
}

pub(super) fn opens(node: &wire::Node) -> Option<Opens> {
    match node {
        wire::Node::Camera { .. } | wire::Node::Screen { .. } | wire::Node::Microphone { .. } => {
            Some(Opens::Device)
        }
        wire::Node::Remote { .. } => Some(Opens::Remote),
        wire::Node::Video { .. } => Some(Opens::Video),
        wire::Node::Web { .. } => Some(Opens::Page(None)),
        wire::Node::Artifact { link, .. } => Some(Opens::Page(Some(link.clone()))),
        _ => None,
    }
}

/// Each piece that opens something, by its path; empty in a copy.
#[derive(Default)]
pub(super) struct Placed(HashMap<AuthoredPath, Opens>);

impl Placed {
    pub(super) fn of(root: &wire::Node) -> Self {
        let mut placed = Self::default();
        commands::walk_authored_paths(root, None, &mut Vec::new(), &mut |node, path| {
            placed.found(node, path);
        });
        placed
    }

    pub(super) fn found(&mut self, node: &wire::Node, path: &AuthoredPath) {
        if let Some(opens) = opens(node) {
            self.0.insert(path.clone(), opens);
        }
    }

    pub(super) fn has(&self, path: &AuthoredPath, opens: &Opens) -> bool {
        self.0.get(path) == Some(opens)
    }
}

impl ViewTree {
    /// Whether the node being drawn is one the tree places, not a copy of it.
    pub(super) fn places(&self, node: &wire::Node) -> bool {
        opens(node).is_some_and(|opens| self.placed.has(&self.authored_path, &opens))
    }

    /// The empty box of a piece drawn where the tree does not place it.
    pub(super) fn unplaced(&self, id: &wire::ElementIdWire, style: wire::StyleId) -> AnyElement {
        div()
            .refine_style(&self.style(style))
            .id(native_id(id))
            .into_any_element()
    }
}
