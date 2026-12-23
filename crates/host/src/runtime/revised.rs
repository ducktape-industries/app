//! The commands a view gives a node once, under the node's `revision` (a list, a uniform list, a web piece, a microphone): heard as the
//! frame that brings them arrives, and held by the node's authored path until whatever carries them out takes them, so a
//! frame nobody drew loses none and a frame sent again repeats none.

use super::{AuthoredPath, enter_scope, walk_authored_paths, wire};
use std::collections::HashMap;

struct Held<C> {
    revision: u64,
    commands: Vec<C>,
}

pub(crate) struct Revised<C>(HashMap<AuthoredPath, Held<C>>);

impl<C> Default for Revised<C> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<C: Clone> Revised<C> {
    pub(crate) fn heard(&mut self, path: &AuthoredPath, revision: u64, commands: &[C]) {
        match self.0.get_mut(path) {
            Some(held) if held.revision == revision => {}
            Some(held) => {
                held.revision = revision;
                held.commands.extend_from_slice(commands);
            }
            None => {
                let commands = commands.to_vec();
                self.0.insert(path.clone(), Held { revision, commands });
            }
        }
    }

    pub(crate) fn take(&mut self, path: &AuthoredPath) -> Vec<C> {
        let held = self.0.get_mut(path);
        held.map_or_else(Vec::new, |held| std::mem::take(&mut held.commands))
    }

    #[cfg(any(feature = "web", feature = "av"))]
    pub(crate) fn retain(&mut self, keeps: impl Fn(&AuthoredPath) -> bool) {
        self.0.retain(|path, _| keeps(path));
    }

    fn holds(&self) -> bool {
        self.0.values().any(|held| !held.commands.is_empty())
    }

    fn give(&mut self, path: &AuthoredPath, commands: &mut Vec<C>) {
        let held = self.take(path);
        if !held.is_empty() {
            *commands = held;
        }
    }

    fn let_go(&mut self) {
        self.0.values_mut().for_each(|held| held.commands.clear());
    }
}

/// The commands of the frames a view merged into its tree since a seat last took that tree.
#[derive(Default)]
pub struct NodeCommands {
    lists: Revised<wire::ListCommand>,
    scrolls: Revised<wire::list::UniformListScrollRequest>,
    webs: Revised<wire::WebCommand>,
    microphones: Revised<wire::MicCommand>,
}

impl NodeCommands {
    pub(super) fn heard(&mut self, root: &wire::Node) {
        walk_authored_paths(root, None, &mut Vec::new(), &mut |node, path| match node {
            wire::Node::List {
                revision, commands, ..
            } => self.lists.heard(path, *revision, commands),
            wire::Node::UniformList {
                revision,
                scroll_request,
                ..
            } => self
                .scrolls
                .heard(path, *revision, scroll_request.as_slice()),
            wire::Node::Web {
                revision, commands, ..
            } => self.webs.heard(path, *revision, commands),
            wire::Node::Microphone {
                revision, commands, ..
            } => self.microphones.heard(path, *revision, commands),
            _ => {}
        });
    }

    pub fn hand(&mut self, root: &mut wire::Node) {
        let holds = self.lists.holds()
            || self.scrolls.holds()
            || self.webs.holds()
            || self.microphones.holds();
        if !holds {
            return;
        }
        self.hand_under(root, None, &mut Vec::new());
        self.lists.let_go();
        self.scrolls.let_go();
        self.webs.let_go();
        self.microphones.let_go();
    }

    fn hand_under(&mut self, node: &mut wire::Node, row: Option<usize>, path: &mut AuthoredPath) {
        let entered_scope = enter_scope(node, row, path);
        match node {
            wire::Node::List { commands, .. } => self.lists.give(path, commands),
            wire::Node::UniformList { scroll_request, .. } => {
                let newest = self.scrolls.take(path).pop();
                *scroll_request = newest.or(*scroll_request);
            }
            wire::Node::Web { commands, .. } => self.webs.give(path, commands),
            wire::Node::Microphone { commands, .. } => self.microphones.give(path, commands),
            _ => {}
        }
        for at in 0..node.children().len() {
            let row = wire::identity::row(node, at);
            self.hand_under(&mut node.children_mut()[at], row, path);
        }
        if entered_scope {
            path.pop();
        }
    }
}

pub(super) fn carries_commands(frame: &wire::Frame) -> bool {
    fn within(node: &wire::Node) -> bool {
        let here = match node {
            wire::Node::List { commands, .. } => !commands.is_empty(),
            wire::Node::UniformList { scroll_request, .. } => scroll_request.is_some(),
            wire::Node::Web { commands, .. } => !commands.is_empty(),
            wire::Node::Microphone { commands, .. } => !commands.is_empty(),
            _ => false,
        };
        here || node.children().iter().any(within)
    }
    super::view::arriving(frame).any(within)
}
