//! Where a page is and what it asks of its owner, whichever engine draws it.

/// Where a page is: what an address bar, a title and the back, forward and
/// stop buttons show. A [`crate::Page`] emits it whenever any of it changes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageState {
    /// The address the page is at: a link followed or a redirect moves it.
    pub url: String,
    pub title: String,
    pub loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub height: Option<u32>,
    pub loaded: Option<Loaded>,
    pub icon_png: Vec<u8>,
    pub found: Option<Found>,
}

/// How the page's last find went: its matches, and the active one, from 1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub matches: u32,
    pub active: u32,
}

/// How the page's own document last loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loaded {
    /// Answered with this HTTP status.
    Answered(u16),
    /// Failed with no answer (refused, unreachable).
    Failed,
}

impl PageState {
    pub fn failed(&self) -> bool {
        match self.loaded {
            Some(Loaded::Answered(status)) => status != 200,
            Some(Loaded::Failed) => true,
            None => false,
        }
    }
}

pub struct Leave(pub String);

/// A page asked, on a person's press or key, for a new window at an address it may load: the
/// owner opens it, once it takes new windows ([`crate::Page::send_new_windows_out`]).
pub struct NewWindow(pub String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    Opened(String),
    Text(String),
    Closed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SocketHeard {
    pub socket: u32,
    pub heard: Heard,
}
