//! Where a page is and what it asks of its owner, whichever engine draws it.
use ducktape_locale::{InEach, Words};
use futures::future::LocalBoxFuture;
use std::rc::Rc;

/// Who wishes to use something, as the page's owner names it to the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asking {
    /// A site of the web, by the host in its address. A yes holds for all of it.
    Site(String),
    /// One document of a network, by the address it was loaded from. A yes holds for it alone, while it is open.
    Document(String),
}

/// What a page wishes to use of the person's, named as a sentence names it. The screen is all of it, and asked each
/// time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wish {
    pub asking: Asking,
    pub uses: InEach<Words>,
    pub shows_the_screen: bool,
}

/// Puts a wish to the person while the future lives, and answers what they said; none where nobody could.
pub type AsksThePerson = Rc<dyn Fn(Wish) -> LocalBoxFuture<'static, Option<bool>>>;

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
