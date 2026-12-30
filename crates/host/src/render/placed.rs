//! The pieces the tree now shown places that open a device, a track, a file or a page, and the
//! pictures it steers. What is heard or sent opens, changes and closes as a tree arrives, drawn or not
//! (`run_placed`); a film or a page opens as it is drawn. A copy of the tree (a page moving away, a node
//! fading out) places none.
use super::*;

/// What a piece opens.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Opens {
    /// a camera, a screen or a microphone
    Device,
    Remote,
    /// a live room, for every voice in it
    Room,
    Video,
    /// a picture whose view steers and hears it, which every tree draws from one cache and opens nothing
    Picture,
    Sound,
    /// a web page, or the artifact it shows
    Page(Option<String>),
}

impl Opens {
    fn is_heard_or_sent(&self) -> bool {
        matches!(self, Self::Device | Self::Remote | Self::Room | Self::Sound)
    }

    fn is_of_a_call(&self) -> bool {
        matches!(self, Self::Device | Self::Remote | Self::Room)
    }
}

/// Where a piece stands, and what it opens there.
type Piece = (AuthoredPath, Opens);

/// Where a piece stood, where it stands now, and what it opens in both.
pub(super) struct Move {
    from: AuthoredPath,
    to: AuthoredPath,
    opens: Opens,
}

fn is_as_it_was(one: &Piece, other: &Piece) -> bool {
    let (wears, opens) = (one.0.last() == other.0.last(), one.1 == other.1);
    wears && opens
}

fn the_one_like<'a>(piece: &Piece, among: &[&'a Piece]) -> Option<&'a Piece> {
    let mut like = among.iter().filter(|other| is_as_it_was(piece, other));
    let one = *like.next()?;
    like.next().is_none().then_some(one)
}

pub(super) fn opens(node: &wire::Node) -> Option<Opens> {
    match node {
        wire::Node::Camera { .. } | wire::Node::Screen { .. } | wire::Node::Microphone { .. } => {
            Some(Opens::Device)
        }
        wire::Node::Remote { .. } => Some(Opens::Remote),
        wire::Node::Voices { .. } => Some(Opens::Room),
        wire::Node::Video { .. } => Some(Opens::Video),
        wire::Node::Image { plays: Some(_), .. } => Some(Opens::Picture),
        wire::Node::Sound { .. } => Some(Opens::Sound),
        wire::Node::Web { .. } => Some(Opens::Page(None)),
        wire::Node::Artifact { link, .. } => Some(Opens::Page(Some(link.clone()))),
        _ => None,
    }
}

fn sends_or_plays_a_track(node: &wire::Node) -> bool {
    match node {
        wire::Node::Camera { publish, .. }
        | wire::Node::Screen { publish, .. }
        | wire::Node::Microphone { publish, .. } => publish.is_some(),
        wire::Node::Remote { .. } | wire::Node::Voices { .. } => true,
        _ => false,
    }
}

/// Each piece that opens or steers something, by its path; empty in a copy. Those heard or sent stand in the
/// order of the document.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Placed {
    opens: HashMap<AuthoredPath, Opens>,
    heard_or_sent: Vec<(AuthoredPath, wire::Node)>,
}

impl Placed {
    pub(super) fn of(tree: &wire::Held, given: &Given) -> Self {
        let mut placed = Self::default();
        tree.each(&mut |place, node| placed.found(node, &place.path));
        placed.takes(given);
        placed
    }

    /// Takes what the frames nobody drew commanded of each microphone.
    fn takes(&mut self, given: &Given) {
        #[cfg(feature = "av")]
        for (path, node) in &mut self.heard_or_sent {
            if let wire::Node::Microphone { commands, .. } = node {
                *commands = given.to_microphone(path, commands).to_vec();
            }
        }
        let _ = given;
    }

    /// Takes in `node`, which stands at `path`.
    pub(super) fn found(&mut self, node: &wire::Node, path: &AuthoredPath) {
        let Some(opens) = opens(node) else {
            return;
        };
        if opens.is_heard_or_sent() {
            self.heard_or_sent.push((path.clone(), node.clone()));
        }
        self.opens.insert(path.clone(), opens);
    }

    /// Lets go of `node`, which stood at `path`.
    pub(super) fn left(&mut self, node: &wire::Node, path: &AuthoredPath) {
        if opens(node).is_some() {
            self.opens.remove(path);
            self.heard_or_sent.retain(|(heard, _)| heard != path);
        }
    }

    /// Puts what a frame moved in the order of `now`, once it is all let go and found.
    pub(super) fn turns(&mut self, now: &wire::Held, given: &Given) {
        (self.heard_or_sent).sort_by_cached_key(|(path, _)| now.at(path));
        self.takes(given);
    }

    pub(super) fn of_a_call(&self) -> Vec<Piece> {
        let pieces = self.opens.iter();
        let of_a_call = pieces.filter(|(_, opens)| opens.is_of_a_call());
        of_a_call
            .map(|(path, opens)| (path.clone(), opens.clone()))
            .collect()
    }

    pub(super) fn moved_since(&self, before: &[Piece]) -> Vec<Move> {
        let now = self.of_a_call();
        let gone: Vec<&Piece> = before.iter().filter(|was| !now.contains(was)).collect();
        let came: Vec<&Piece> = now.iter().filter(|is| !before.contains(is)).collect();
        let moves = gone.iter().filter_map(|was| {
            the_one_like(was, &gone)?;
            let (to, opens) = the_one_like(was, &came)?.clone();
            let from = was.0.clone();
            Some(Move { from, to, opens })
        });
        moves.collect()
    }

    fn opens_anything(&self) -> bool {
        self.opens.values().any(|opens| *opens != Opens::Picture)
    }

    pub(super) fn has(&self, path: &AuthoredPath, opens: &Opens) -> bool {
        self.opens.get(path) == Some(opens)
    }
}

impl ViewTree {
    pub(super) fn keeps_open(&mut self, moves: &[Move]) {
        for Move { from, to, opens } in moves {
            match opens {
                Opens::Device => {
                    self.media.carries(from, to);
                    self.calls.carries_what_is_sent(from, to);
                }
                Opens::Remote => self.calls.carries_who_is_heard(from, to),
                Opens::Room => self.calls.carries_a_room(from, to),
                Opens::Video | Opens::Picture | Opens::Sound | Opens::Page(_) => {}
            }
        }
    }

    pub(crate) fn holds_a_device(&self) -> bool {
        self.placed.opens_anything()
    }

    pub(crate) fn shows_a_call(&self) -> bool {
        self.placed.opens.values().any(Opens::is_of_a_call)
    }

    pub(crate) fn is_in_a_live_room(&self) -> bool {
        let mut pieces = self.placed.heard_or_sent.iter();
        pieces.any(|(_, node)| sends_or_plays_a_track(node))
    }

    pub(crate) fn plays_or_sends(&self) -> bool {
        !self.placed.heard_or_sent.is_empty()
    }

    pub(crate) fn run_undrawn(&mut self, cx: &mut Context<Self>) {
        let opened = self.run_placed(cx);
        if !opened.is_empty() {
            self.touch_all(&opened, cx);
        }
    }

    pub(super) fn run_placed(&mut self, cx: &mut Context<Self>) -> Vec<AuthoredPath> {
        let pieces = std::mem::take(&mut self.placed.heard_or_sent);
        let mut opened = Vec::new();
        for (path, node) in &pieces {
            if self.run_piece(path, node, cx) {
                opened.push(path.clone());
            }
        }
        self.placed.heard_or_sent = pieces;
        #[cfg(feature = "call")]
        self.hear_the_rooms(cx);
        self.touch_voices(cx);
        opened
    }

    fn run_piece(
        &mut self,
        path: &AuthoredPath,
        node: &wire::Node,
        cx: &mut Context<Self>,
    ) -> bool {
        match node {
            #[cfg(feature = "av")]
            wire::Node::Camera { .. } => self.run_camera(path, node, cx),
            #[cfg(feature = "av")]
            wire::Node::Screen { .. } => self.run_screen(path, node, cx),
            #[cfg(feature = "av")]
            wire::Node::Microphone { .. } => self.run_microphone(path, node, cx),
            #[cfg(feature = "call")]
            wire::Node::Remote { .. } => self.run_remote(path, node, cx),
            #[cfg(feature = "call")]
            wire::Node::Voices { .. } => {
                self.run_voices(path, node, cx);
                false
            }
            wire::Node::Sound { .. } => {
                self.run_sound(path, node, cx);
                false
            }
            _ => false,
        }
    }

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
