//! The commands a view gives a node once, under the node's `revision` (a list, a uniform list, a web piece, a microphone, a film, a
//! picture that moves): heard as the frame that brings them arrives, and held by the node's authored path until whatever carries them out takes them, so a
//! frame nobody drew loses none and a frame sent again repeats none.

use super::{AuthoredPath, wire};
use std::collections::HashMap;

/// The newest revision heard of each node, and the commands nothing has carried out yet.
pub(crate) struct Revised<C> {
    heard: HashMap<AuthoredPath, u64>,
    waiting: HashMap<AuthoredPath, Vec<C>>,
}

impl<C> Default for Revised<C> {
    fn default() -> Self {
        Self {
            heard: HashMap::new(),
            waiting: HashMap::new(),
        }
    }
}

impl<C: Clone> Revised<C> {
    pub(crate) fn heard(&mut self, path: &AuthoredPath, revision: u64, commands: &[C]) {
        if self.heard.get(path) == Some(&revision) {
            return;
        }
        self.heard.insert(path.clone(), revision);
        if !commands.is_empty() {
            let waiting = self.waiting.entry(path.clone()).or_default();
            waiting.extend_from_slice(commands);
        }
    }

    pub(crate) fn take(&mut self, path: &AuthoredPath) -> Vec<C> {
        self.waiting.remove(path).unwrap_or_default()
    }

    pub(crate) fn leave(&mut self, path: &AuthoredPath) -> (Option<u64>, Vec<C>) {
        (self.heard.remove(path), self.take(path))
    }

    pub(crate) fn place(
        &mut self,
        path: &AuthoredPath,
        (revision, waiting): (Option<u64>, Vec<C>),
    ) {
        if let Some(revision) = revision {
            self.heard.insert(path.clone(), revision);
        }
        if !waiting.is_empty() {
            self.waiting.insert(path.clone(), waiting);
        }
    }

    #[cfg(feature = "av")]
    pub(crate) fn carries(&mut self, from: &AuthoredPath, to: &AuthoredPath) {
        let commands = self.leave(from);
        self.place(to, commands);
    }

    pub(crate) fn retain(&mut self, keeps: impl Fn(&AuthoredPath) -> bool) {
        self.heard.retain(|path, _| keeps(path));
        self.waiting.retain(|path, _| keeps(path));
    }

    fn take_all(&mut self) -> HashMap<AuthoredPath, Vec<C>> {
        std::mem::take(&mut self.waiting)
    }
}

/// The films whose old places went and whose new places came in one frame.
#[derive(Default)]
pub(crate) struct Films<T> {
    gone: Vec<(AuthoredPath, T)>,
    came: Vec<AuthoredPath>,
}

impl<T> Films<T> {
    pub(crate) fn leaves(
        &mut self,
        node: &wire::Node,
        path: &AuthoredPath,
        now: &wire::Held,
        take: impl FnOnce() -> T,
    ) {
        let wire::Node::Video { file, .. } = node else {
            return;
        };
        if !same_film(now, path, file) {
            self.gone.push((path.clone(), take()));
        }
    }

    pub(crate) fn comes(
        &mut self,
        node: &wire::Node,
        path: &AuthoredPath,
        was: &wire::Held,
    ) -> bool {
        let wire::Node::Video { file, .. } = node else {
            return false;
        };
        if same_film(was, path, file) {
            return false;
        }
        self.came.push(path.clone());
        true
    }

    pub(crate) fn arrive(
        self,
        was: &wire::Held,
        now: &wire::Held,
        mut put: impl FnMut(&AuthoredPath, Option<T>, &wire::Node),
    ) {
        let mut leaving = HashMap::new();
        for (path, held) in self.gone {
            if let Some((film, _)) = film_at(was, &path) {
                leaving
                    .entry(film)
                    .and_modify(|one| *one = None)
                    .or_insert(Some(held));
            }
        }
        let mut arriving = HashMap::new();
        for path in self.came {
            if let Some((film, node)) = film_at(now, &path) {
                arriving
                    .entry(film)
                    .or_insert_with(Vec::new)
                    .push((path, node));
            }
        }
        for (film, places) in arriving {
            let mut held = leaving
                .remove(&film)
                .flatten()
                .filter(|_| places.len() == 1);
            for (path, node) in places {
                put(&path, held.take(), node);
            }
        }
    }
}

fn same_film(tree: &wire::Held, path: &AuthoredPath, file: &wire::VideoFile) -> bool {
    matches!(tree.find(path), Some(wire::Node::Video { file: other, .. }) if other == file)
}

#[derive(Hash, PartialEq, Eq)]
struct Film<'a> {
    id: &'a wire::ElementIdWire,
    name: &'a str,
    blobs: &'a [[u8; 32]],
    lengths: &'a [u64],
}

fn film_at<'a>(tree: &'a wire::Held, path: &AuthoredPath) -> Option<(Film<'a>, &'a wire::Node)> {
    let node @ wire::Node::Video { id, file, .. } = tree.find(path)? else {
        return None;
    };
    let wire::VideoFile {
        name,
        blobs,
        lengths,
    } = file;
    Some((
        Film {
            id,
            name,
            blobs,
            lengths,
        },
        node,
    ))
}

/// What a view asks of a node that plays along a line of time, under its revision.
pub(crate) fn asked_of_what_plays(node: &wire::Node) -> Option<(u64, &[wire::PlayCommand])> {
    match node {
        wire::Node::Video {
            revision, commands, ..
        } => Some((*revision, commands)),
        wire::Node::Image {
            plays: Some(plays), ..
        } => Some((plays.revision, &plays.commands)),
        _ => None,
    }
}

/// The commands of the frames a view merged into its tree since a seat last took that tree.
#[derive(Default)]
pub struct NodeCommands {
    lists: Revised<wire::ListCommand>,
    scrolls: Revised<wire::list::UniformListScrollRequest>,
    plays: Revised<wire::PlayCommand>,
    #[cfg(any(test, feature = "web"))]
    webs: Revised<wire::WebCommand>,
    #[cfg(any(test, feature = "av"))]
    microphones: Revised<wire::MicCommand>,
}

/// What [`NodeCommands`] held, by the path of the node each was given: handed beside the tree,
/// whose nodes say the commands of the newest frame alone.
#[derive(Default)]
pub struct Given {
    lists: HashMap<AuthoredPath, Vec<wire::ListCommand>>,
    scrolls: HashMap<AuthoredPath, Vec<wire::list::UniformListScrollRequest>>,
    plays: HashMap<AuthoredPath, Vec<wire::PlayCommand>>,
    #[cfg(any(test, feature = "web"))]
    webs: HashMap<AuthoredPath, Vec<wire::WebCommand>>,
    #[cfg(any(test, feature = "av"))]
    microphones: HashMap<AuthoredPath, Vec<wire::MicCommand>>,
}

impl NodeCommands {
    pub(super) fn arrived(
        &mut self,
        was: Option<&wire::Held>,
        now: &wire::Held,
        moved: &wire::Moved,
    ) {
        let Some(was) = was else {
            now.each(&mut |place, node| self.heard(node, &place.path));
            return;
        };
        let mut films = Films::default();
        moved.each_in(was, &mut |place, node| {
            films.leaves(node, &place.path, now, || self.plays.leave(&place.path));
        });
        moved.each_in(now, &mut |place, node| {
            if !films.comes(node, &place.path, was) {
                self.heard(node, &place.path);
            }
        });
        films.arrive(was, now, |path, commands, node| {
            self.plays.leave(path);
            self.plays.place(path, commands.unwrap_or_default());
            self.heard(node, path);
        });
    }

    fn heard(&mut self, node: &wire::Node, path: &AuthoredPath) {
        if let Some((revision, commands)) = asked_of_what_plays(node) {
            self.plays.heard(path, revision, commands);
        }
        match node {
            wire::Node::List {
                revision, commands, ..
            } => self.lists.heard(path, *revision, commands),
            wire::Node::UniformList {
                revision,
                scroll_request,
                ..
            } => (self.scrolls).heard(path, *revision, scroll_request.as_slice()),
            #[cfg(any(test, feature = "web"))]
            wire::Node::Web {
                revision, commands, ..
            } => self.webs.heard(path, *revision, commands),
            #[cfg(any(test, feature = "av"))]
            wire::Node::Microphone {
                revision, commands, ..
            } => self.microphones.heard(path, *revision, commands),
            _ => {}
        }
    }

    pub fn take(&mut self) -> Given {
        Given {
            lists: self.lists.take_all(),
            scrolls: self.scrolls.take_all(),
            plays: self.plays.take_all(),
            #[cfg(any(test, feature = "web"))]
            webs: self.webs.take_all(),
            #[cfg(any(test, feature = "av"))]
            microphones: self.microphones.take_all(),
        }
    }
}

impl Given {
    pub(crate) fn to_list<'a>(
        &'a self,
        path: &AuthoredPath,
        newest: &'a [wire::ListCommand],
    ) -> &'a [wire::ListCommand] {
        self.lists.get(path).map_or(newest, Vec::as_slice)
    }

    pub(crate) fn to_uniform_list(
        &self,
        path: &AuthoredPath,
    ) -> Option<&wire::list::UniformListScrollRequest> {
        self.scrolls.get(path)?.last()
    }

    pub(crate) fn to_what_plays<'a>(
        &'a self,
        path: &AuthoredPath,
        newest: &'a [wire::PlayCommand],
    ) -> &'a [wire::PlayCommand] {
        self.plays.get(path).map_or(newest, Vec::as_slice)
    }

    #[cfg(any(test, feature = "web"))]
    pub(crate) fn to_web<'a>(
        &'a self,
        path: &AuthoredPath,
        newest: &'a [wire::WebCommand],
    ) -> &'a [wire::WebCommand] {
        self.webs.get(path).map_or(newest, Vec::as_slice)
    }

    #[cfg(any(test, feature = "av"))]
    pub(crate) fn to_microphone<'a>(
        &'a self,
        path: &AuthoredPath,
        newest: &'a [wire::MicCommand],
    ) -> &'a [wire::MicCommand] {
        self.microphones.get(path).map_or(newest, Vec::as_slice)
    }
}

#[cfg(all(test, feature = "av"))]
mod tests {
    use super::*;

    fn at(place: &str) -> AuthoredPath {
        let name = |name: &str| wire::ElementIdWire::Name(name.to_owned().into());
        vec![name(place), name("mic")]
    }

    #[test]
    fn a_node_put_elsewhere_hears_none_of_its_commands_again_and_loses_none() {
        let mut commands = Revised::default();
        commands.heard(&at("check"), 1, &["record"]);
        assert_eq!(commands.take(&at("check")), ["record"]);
        commands.heard(&at("check"), 2, &["stop"]);
        commands.carries(&at("check"), &at("room"));
        commands.heard(&at("room"), 2, &["stop"]);
        assert_eq!(commands.take(&at("room")), ["stop"]);
        commands.heard(&at("room"), 2, &["stop"]);
        assert!(commands.take(&at("room")).is_empty());
    }
}
