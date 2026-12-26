//! The consoles this app has: the one in front, those behind it, each of its own network, and the
//! network being tried from one of them. Whether a console's network is signed in is its `Screen`'s
//! to say; a console keeps only what is its own window's.
use super::{Net, Screen};
use crate::backend::Layout;
use crate::runtime::WindowKey;
use crate::shell::{WindowKind, windows};
use gpui_kit::{App, Bounds, Pixels, Size, Task, WindowBounds};

/// The shape a console's window takes: the launcher until its network is signed in, then its desk,
/// or, where each program has a window of its own, the control center.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Form {
    Launcher,
    Desk,
    ControlCenter,
}

impl Form {
    pub(super) fn of(net: &Net, layout: Layout, cx: &App) -> Self {
        match signed_in(net, cx) {
            true => Self::signed_in_to(layout),
            false => Self::Launcher,
        }
    }

    pub(super) fn signed_in_to(layout: Layout) -> Self {
        match layout {
            Layout::Headless => Self::ControlCenter,
            Layout::MenuBar | Layout::Sidebar => Self::Desk,
        }
    }

    pub(super) fn least(
        self,
        net: &Net,
        display: Option<Bounds<Pixels>>,
        cx: &App,
    ) -> Size<Pixels> {
        match self {
            Self::ControlCenter => windows::drawn_whole(windows::CONTROL_CENTER_LEAST, display, cx),
            Self::Desk | Self::Launcher => windows::min_size(&net.network, WindowKind::Console),
        }
    }
}

pub(super) fn signed_in(net: &Net, cx: &App) -> bool {
    *net.screen.read(cx).get() == Screen::Desk
}

/// A network's console: its Net, its window while one is open, and what is kept for that window:
/// its shape, where its desk and its control center go, the size it was last asked to take, the
/// chain its kept windows came up under, and the program last shown, which an untouched desk opens.
/// Where the desk goes and what came up end with the window, unless the network's windows stand
/// without a console.
pub(super) struct Console {
    pub(super) net: Net,
    pub(super) key: Option<WindowKey>,
    pub(super) form: Form,
    desk_bounds: Option<WindowBounds>,
    control_center_bounds: Option<WindowBounds>,
    pub(super) asked: Option<Size<Pixels>>,
    pub(super) taken_up: Option<String>,
    pub(super) last_shown: Option<&'static str>,
}

impl Console {
    pub(super) fn of(net: &Net, form: Form) -> Self {
        Self {
            net: net.clone(),
            key: None,
            form,
            desk_bounds: None,
            control_center_bounds: None,
            asked: None,
            taken_up: None,
            last_shown: None,
        }
    }

    pub(super) fn place(&self, form: Form) -> Option<WindowBounds> {
        match form {
            Form::Launcher => None,
            Form::Desk => self.desk_bounds,
            Form::ControlCenter => self.control_center_bounds,
        }
    }

    pub(super) fn set_place(&mut self, form: Form, place: Option<WindowBounds>) {
        match form {
            Form::Launcher => {}
            Form::Desk => self.desk_bounds = place,
            Form::ControlCenter => self.control_center_bounds = place,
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

    pub(super) fn nearest_first(&self) -> impl Iterator<Item = &Console> {
        std::iter::once(&self.front).chain(self.behind.iter().rev())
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

    pub(super) fn has_open_behind(&self, net: &Net) -> bool {
        (self.behind.iter()).any(|console| console.net == *net && console.key.is_some())
    }

    pub(super) fn forget_behind(&mut self, net: &Net) {
        self.behind.retain(|console| console.net != *net);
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

    pub(super) fn bring(&mut self, net: &Net, form: Form, stays: bool) {
        let at = self.behind.iter().position(|console| console.net == *net);
        let next = at.map_or_else(|| Console::of(net, form), |at| self.behind.remove(at));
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
            console.control_center_bounds = None;
            if !stays {
                console.taken_up = None;
                console.desk_bounds = None;
            }
        }
    }
}
