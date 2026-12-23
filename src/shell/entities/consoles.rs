//! The consoles this app has: the one in front, those behind it, each of its own network, and the
//! network being tried from one of them. Whether a console's network is signed in is its `Screen`'s
//! to say; a console keeps only what is its own window's.
use super::{Net, Screen};
use crate::runtime::WindowKey;
use gpui_kit::{App, Pixels, Size, Task, WindowBounds};

/// The shape a console's window was last given.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Form {
    Launcher,
    Desk,
}

impl Form {
    pub(super) fn of(net: &Net, cx: &App) -> Self {
        match net.screen.read(cx).get() {
            Screen::Desk => Self::Desk,
            _ => Self::Launcher,
        }
    }
}

/// A network's console: its Net, its window while one is open, and what is kept for that window:
/// its shape, where its desk goes, the size it was last asked to take, the chain its kept windows
/// came up under, and the program last shown, which an untouched desk opens. Where the desk goes
/// and what came up end with the window, unless the network's windows stand without a console.
pub(super) struct Console {
    pub(super) net: Net,
    pub(super) key: Option<WindowKey>,
    pub(super) form: Form,
    pub(super) desk_bounds: Option<WindowBounds>,
    pub(super) asked: Option<Size<Pixels>>,
    pub(super) taken_up: Option<String>,
    pub(super) last_shown: Option<&'static str>,
}

impl Console {
    pub(super) fn of(net: &Net, cx: &App) -> Self {
        Self {
            net: net.clone(),
            key: None,
            form: Form::of(net, cx),
            desk_bounds: None,
            asked: None,
            taken_up: None,
            last_shown: None,
        }
    }
}

/// A network a person asked for that no window shows yet, `by` the network it was asked from.
pub(super) enum Trying {
    /// Whether the person may visit it as a guest is being asked; dropped, nobody waits for it.
    Asking { _asked: Task<()> },
    /// Its node is being reached; `link` opens there once it answers.
    Reaching {
        net: Box<Net>,
        by: Box<Net>,
        link: Option<String>,
    },
}

pub(super) struct Consoles {
    pub(super) front: Console,
    behind: Vec<Console>,
    pub(super) trying: Option<Trying>,
}

impl Consoles {
    pub(super) fn new(front: Console) -> Self {
        Self {
            front,
            behind: Vec::new(),
            trying: None,
        }
    }

    pub(super) fn all(&self) -> impl Iterator<Item = &Console> {
        std::iter::once(&self.front).chain(&self.behind)
    }

    pub(super) fn all_mut(&mut self) -> impl Iterator<Item = &mut Console> {
        std::iter::once(&mut self.front).chain(&mut self.behind)
    }

    pub(super) fn of(&self, net: &Net) -> Option<&Console> {
        self.all().find(|console| console.net == *net)
    }

    pub(super) fn of_mut(&mut self, net: &Net) -> Option<&mut Console> {
        self.all_mut().find(|console| console.net == *net)
    }

    pub(super) fn shown_in(&self, key: WindowKey) -> Option<&Console> {
        self.all().find(|console| console.key == Some(key))
    }

    pub(super) fn has_behind(&self, net: &Net) -> bool {
        self.behind.iter().any(|console| console.net == *net)
    }

    pub(super) fn is_trying(&self, net: &Net) -> bool {
        self.reaching() == Some(net)
    }

    pub(super) fn reaching(&self) -> Option<&Net> {
        match &self.trying {
            Some(Trying::Reaching { net, .. }) => Some(net),
            Some(Trying::Asking { .. }) | None => None,
        }
    }

    pub(super) fn bring(&mut self, net: &Net, stays: bool, cx: &App) {
        let at = self.behind.iter().position(|console| console.net == *net);
        let next = at.map_or_else(|| Console::of(net, cx), |at| self.behind.remove(at));
        let was = std::mem::replace(&mut self.front, next);
        if stays {
            self.behind.push(was);
        }
    }

    pub(super) fn next_behind(&self) -> Option<&Net> {
        self.behind.last().map(|console| &console.net)
    }

    pub(super) fn closed(&mut self, key: WindowKey, stays: bool) {
        if !stays {
            self.behind.retain(|console| console.key != Some(key));
        }
        if let Some(console) = self.all_mut().find(|console| console.key == Some(key)) {
            console.key = None;
            if !stays {
                console.taken_up = None;
                console.desk_bounds = None;
            }
        }
    }
}
