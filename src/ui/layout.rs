//! Which view is where: each native window's panes, the places its desk is
//! shared between, and which pane has the keys. Each window's `Desk` (a
//! `shell::entities` slice) holds one and moves it by its methods; the
//! shell draws it and reports the desk's size. What is open fills the desk,
//! or the desk is split into places that share it with no gap and no pane
//! over another (`split::Split`). A place holds every pane opened in it, in
//! the order their tabs stand (`tabs`), and shows one; the pane with the keys
//! is always one that shows. A pane stays in the place it opened in until a
//! person drags it out: turning to it shows it there.
//! While the network's programs are unread, the panes that need them are kept
//! where they are and are not on the desk: `shown`, `covered` and `front`
//! answer over the panes that are, so no reader takes the others away.

mod split;
pub(crate) use split::{Axis, LINE, Line, Place, Split};

use crate::runtime::Network;
use ducktape_host::session::TextSize;
use std::sync::atomic::{AtomicU64, Ordering};

/// The least any pane is as wide as; a view that says it needs more has more (`least_width`).
pub(crate) const MIN_WIDTH: f32 = 320.;
pub(crate) const MIN_HEIGHT: f32 = 220.;
/// How far from a pane's middle, as a share of the way to its sides, what is let go still opens in it whole.
const MIDDLE: f32 = 0.25;
/// A pane's strip on the desk, along its top; in an OS window of its own it is `TITLE`, a title bar's.
pub(crate) const STRIP: f32 = 36.;
pub(crate) const TITLE: f32 = 32.;
pub(crate) use crate::render::GRAB;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Frame {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) w: f32,
    pub(crate) h: f32,
}

/// What a pane holds: a program's view, or something of the app's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Content {
    /// Nothing yet: it lists what may open in it.
    #[default]
    Empty,
    Help,
    Memory,
    Settings,
    HaloLog,
    View(&'static str),
}

impl From<&'static str> for Content {
    fn from(program: &'static str) -> Self {
        Self::View(program)
    }
}

/// What starts the word of everything of the app's own, as no program's name does.
const OWN: &str = "ducktape:";

impl Content {
    /// The one word it goes by outside the app: in an arrangement kept on disk and to whoever asks what
    /// a window shows.
    pub(crate) const fn word(self) -> &'static str {
        match self {
            Self::Empty => "",
            Self::Help => "ducktape:help",
            Self::Memory => "ducktape:memory",
            Self::Settings => "ducktape:settings",
            Self::HaloLog => "ducktape:halo-log",
            Self::View(program) => program,
        }
    }

    /// What `word` names; none where it names something of the app's own that this build no longer makes.
    pub(crate) fn read(word: &str) -> Option<Self> {
        let own = [
            Self::Empty,
            Self::Help,
            Self::Memory,
            Self::Settings,
            Self::HaloLog,
        ];
        let named = own.into_iter().find(|content| content.word() == word);
        let is_a_view = || !word.starts_with(OWN);
        named.or_else(|| is_a_view().then(|| Self::View(crate::runtime::intern(word))))
    }

    /// The program whose view it is.
    pub(crate) fn program(self) -> Option<&'static str> {
        match self {
            Self::View(program) => Some(program),
            Self::Empty | Self::Help | Self::Memory | Self::Settings | Self::HaloLog => None,
        }
    }
}

pub(crate) fn fresh_instance() -> u64 {
    static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);
    NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed)
}

/// How narrow a pane of `program`'s may be: what its view says, as far as `network` knows it yet.
pub(crate) fn least_width(network: &Network, program: &str) -> f32 {
    let says = network.min_width(program);
    says.map_or(MIN_WIDTH, |says| says.max(MIN_WIDTH))
}

/// Which pane of a program an opening takes, when the desk has one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Seat<'a> {
    /// Any pane of the program, for a place with no item of its own.
    Any,
    /// Only a pane showing the program's root, with no item and no link in it or on its way there.
    Root,
    /// A new item can take a root in the place with the keys. It claims its tab before its view starts.
    Item(&'a str),
}

impl Seat<'_> {
    fn takes(self, pane: &Pane, content: Content) -> bool {
        let shows_root = pane.item().is_none() & pane.showing.is_none();
        (pane.content == content)
            & match self {
                Seat::Any => true,
                Seat::Root | Seat::Item(_) => shows_root,
            }
    }
}

/// Whether the name of what a pane shows is still to come, while the pane goes by its program's.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Name {
    /// Its view has said nothing yet.
    #[default]
    Unsaid,
    /// It was handed a route before that, and its view has said neither where it is nor what that is called,
    /// nor stands whole there.
    OnItsWay,
    /// Its view names things, and the name of the one it is at has not come.
    Out,
    /// Nothing else is coming: its view is at its home, gives what it shows no name, or is not there.
    Settled,
}

/// A window on the desk. Its `item` and `title` are of one place and change together: while it `awaits_item`,
/// its view is at a place whose item it has not named, they are the last place's, and `title_said` waits.
/// `title` is what its view says, and `called` an item with what the view called it: a view that begins anew
/// says no title until it has read that again, and what the pane goes by (`Pane::title`) stands meanwhile.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Pane {
    pub(crate) content: Content,
    pub(crate) instance: u64,
    title: Option<String>,
    title_said: Option<String>,
    called: Option<(String, String)>,
    name: Name,
    pub(crate) showing: Option<String>,
    pub(crate) item: Option<String>,
    awaits_item: bool,
    pub(crate) opened_for: Option<String>,
    pub(crate) window_link: Option<WindowLink>,
    pub(crate) text_size: Option<TextSize>,
    /// How narrow it may be; `Layout::settle` keeps it what its view says.
    pub(crate) least: f32,
}

/// The link that made this pane in a window of its own, even after the pane moves.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WindowLink {
    pub(crate) route: Option<String>,
}

impl Pane {
    pub(crate) fn new(content: impl Into<Content>) -> Self {
        Self {
            content: content.into(),
            instance: fresh_instance(),
            title: None,
            title_said: None,
            called: None,
            name: Name::default(),
            showing: None,
            item: None,
            awaits_item: false,
            opened_for: None,
            window_link: None,
            text_size: None,
            least: MIN_WIDTH,
        }
    }

    /// Whether it goes by its program's name only until its view has said what it shows.
    pub(crate) fn name_is_out(&self) -> bool {
        self.title().is_none() && matches!(self.name, Name::OnItsWay | Name::Out)
    }

    pub(crate) fn title(&self) -> Option<&str> {
        let place = self.item.as_deref().or(self.opened_for.as_deref());
        let called = self.called.as_ref();
        let called_here = called.filter(|(item, _)| Some(&**item) == place);
        (self.title.as_deref()).or(called_here.map(|(_, title)| &**title))
    }

    fn takes_title(&mut self, title: Option<String>) -> bool {
        let title = title.filter(|title| !title.is_empty());
        if self.title == title {
            return false;
        }
        self.name = match title.is_none() && self.item().is_some() {
            true => Name::Out,
            false => Name::Settled,
        };
        self.title = title;
        true
    }

    fn keeps_its_title(&mut self) {
        if let Some((item, title)) = self.item().zip(self.title.as_deref()) {
            self.called = Some((item.to_owned(), title.to_owned()));
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.content == Content::Empty
    }

    /// The program whose view is in it; none for what is the app's own.
    pub(crate) fn program(&self) -> Option<&'static str> {
        self.content.program()
    }

    pub(crate) fn item_here(&self) -> Option<&str> {
        self.item.as_deref().filter(|_| !self.awaits_item)
    }

    pub(crate) fn item(&self) -> Option<&str> {
        self.item_here().or(self.opened_for.as_deref())
    }

    pub(crate) fn holds(&self, program: &str, item: &str) -> bool {
        (self.program() == Some(program)) & (self.item() == Some(item))
    }

    pub(crate) fn is_view(&self) -> bool {
        self.program().is_some()
    }

    /// What it shows is opened out of the network's programs.
    fn needs_programs(&self) -> bool {
        self.is_view() || self.is_empty()
    }

    /// Whether the console's desk may hold it. Settings stands in windows of its own alone: the page
    /// it is on is the app's, open while such a window is, and no pane's.
    pub(crate) fn pops_in(&self) -> bool {
        self.content != Content::Settings
    }

    pub(crate) fn link(&self, chain: &str) -> Option<String> {
        ducktape_host::runtime::link_to(chain, self.program()?, self.showing.as_deref())
    }
}

/// `over` is how much of the desk's top a notice stands over: the places stay where they are, and what
/// is under it is what of them is seen.
/// `alone` is a split desk showing only the pane with the keys, the split kept for when it is wanted back.
#[derive(Clone, Default, Debug, PartialEq)]
pub(crate) struct Layout {
    pub(crate) panes: Vec<Pane>,
    split: Split,
    focused: usize,
    unread: bool,
    pub(crate) desk: Option<(f32, f32)>,
    pub(crate) over: f32,
    pub(crate) initialized: bool,
    alone: bool,
}

/// Where something let go over the desk opens: on that side of the pane `at`, or in its place; on a bare
/// desk, all of it. A tab let go along the strip it is in already is `in_place_of` the one it is over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Landing {
    pub(crate) at: Option<u64>,
    pub(crate) side: Option<Side>,
    pub(crate) in_place_of: Option<u64>,
}

/// The tab at this far across the page in the strip of that pane, or the nearest to it there, and where it
/// stands on the page.
pub(crate) type TabAt<'a> = &'a dyn Fn(u64, f32) -> Option<(u64, Frame)>;

/// What a person carries over the desk: a pane of it by its strip, or something that opens in a pane that
/// may be this narrow.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Moving {
    Pane(u64),
    New(f32),
}

/// `landing` is shown over the room it takes, the others over the pane each is a side of, and what is let go on
/// a strip over that strip.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Offer {
    pub(crate) landing: Option<Spot>,
    pub(crate) nearest: Option<Spot>,
    pub(crate) others: Vec<Spot>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Spot {
    pub(crate) landing: Landing,
    pub(crate) over: Frame,
    pub(crate) becomes: Becomes,
}

/// What is let go becomes a place of the desk's, or a tab of a pane that shows something already; a tab let go
/// on its own strip is one of its row still.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Becomes {
    Place,
    Tab { on_the_strip: bool },
    OneOfItsRow,
}

impl Becomes {
    pub(crate) fn is_on_a_strip(self) -> bool {
        matches!(
            self,
            Becomes::Tab { on_the_strip: true } | Becomes::OneOfItsRow
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum PaneMessage {
    Select(&'static str),
    Open(&'static str),
    Aside(&'static str),
    Another(Content),
    Close(usize),
    /// Every pane with a tab in the strip of this one.
    CloseTabs(usize),
    Focus(usize),
    PopOut {
        index: usize,
        at: Option<gpui_kit::Bounds<gpui_kit::Pixels>>,
    },
    PopIn,
    Back,
    Forward,
    /// The keys to the next place.
    Cycle {
        forward: bool,
    },
    /// The keys to the next tab.
    Turn {
        forward: bool,
    },
    /// The keys to the tab so many after the first.
    Tab(usize),
    /// The keys to the place so many after the first.
    Place(usize),
    /// The keys to the place on that side.
    Go(Side),
    /// The pane with the keys one step to that side.
    Carry(Side),
    /// The line of the place with the keys moved that way.
    Size(Side),
    Alone(usize),
    Put(usize, Landing),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

/// Whether `pane` is `content` at `opened_for`, or at its root where nothing is asked of it.
fn shows(pane: &Pane, content: Content, opened_for: Option<&str>) -> bool {
    match opened_for {
        Some(item) => (pane.content == content) & (pane.item() == Some(item)),
        None => Seat::Root.takes(pane, content),
    }
}

impl Layout {
    /// The network's programs are unread: the panes that need them are off the desk.
    pub(crate) fn unread(&self) -> bool {
        self.unread
    }

    pub(crate) fn set_unread(&mut self, unread: bool) {
        self.unread = unread;
    }

    fn on_the_desk(&self, index: usize) -> bool {
        let pane = self.panes.get(index);
        pane.is_some_and(|pane| !(self.unread && pane.needs_programs()))
    }

    pub(crate) fn needs_programs(&self) -> bool {
        self.panes.iter().any(Pane::needs_programs)
    }

    pub(crate) fn index_of(&self, instance: u64) -> Option<usize> {
        self.panes.iter().position(|pane| pane.instance == instance)
    }

    /// The pane that has the keys, and is what a key acts on.
    pub(crate) fn front(&self) -> Option<usize> {
        let kept = Some(self.focused).filter(|&index| self.on_the_desk(index));
        kept.or_else(|| self.tops().first().copied())
    }

    pub(crate) fn front_pane(&self) -> Option<&Pane> {
        self.front().map(|index| &self.panes[index])
    }

    /// The pane last given the keys, on the desk or not: what an opening, the history and the
    /// arrangement on disk go by. What a person sees with the keys is `front`.
    pub(crate) fn focused(&self) -> usize {
        self.focused
    }

    pub(crate) fn split(&self) -> &Split {
        &self.split
    }

    pub(crate) fn alone(&self) -> bool {
        self.alone
    }

    fn is_on_the_desk(&self, instance: u64) -> bool {
        let index = self.index_of(instance);
        index.is_some_and(|index| self.on_the_desk(index))
    }

    fn top_of(&self, place: &Place) -> Option<u64> {
        place.shown_of(|instance| self.is_on_the_desk(instance))
    }

    /// What each place shows, whether or not the others stand beside it now.
    fn tops(&self) -> Vec<usize> {
        let places = self.split.places().into_iter();
        places
            .filter_map(|place| self.index_of(self.top_of(place)?))
            .collect()
    }

    /// What the places share: the desk, whatever stands over its top.
    fn whole(&self) -> Option<Frame> {
        self.desk.map(|(w, h)| Frame { x: 0., y: 0., w, h })
    }

    /// What of the desk is seen: what is under what stands over its top.
    fn page(&self) -> Option<Frame> {
        self.whole().map(|desk| desk.under(self.over))
    }

    /// The desk as it is seen: every place that shows something, or only the pane with the keys where
    /// it stands alone or the desk is too small for them all.
    fn seen(&self) -> Option<Split> {
        match self.shows_every_place() {
            true => self.every_place(),
            false => self.front_pane().map(|pane| Split::one(pane.instance)),
        }
    }

    pub(crate) fn shows_every_place(&self) -> bool {
        !self.alone & self.all_fits()
    }

    fn every_place(&self) -> Option<Split> {
        self.split.seen(&|place| self.top_of(place))
    }

    fn all_fits(&self) -> bool {
        let Some((desk, all)) = self.whole().zip(self.every_place()) else {
            return true;
        };
        all.fits(desk, &|instance| self.least(instance))
    }

    fn least(&self, instance: u64) -> f32 {
        let index = self.index_of(instance);
        index.map_or(MIN_WIDTH, |index| self.panes[index].least)
    }

    /// Each pane as wide as its view says it must be, as far as `network` knows it yet.
    pub(crate) fn settle(&mut self, network: &Network) {
        for pane in &mut self.panes {
            pane.least =
                (pane.program()).map_or(MIN_WIDTH, |program| least_width(network, program));
        }
    }

    pub(crate) fn shown(&self) -> Vec<usize> {
        let seen = self.seen();
        let places = seen.iter().flat_map(|seen| seen.places());
        places
            .filter_map(|place| self.index_of(place.shown()?))
            .collect()
    }

    /// The panes a person turns to where `instance` stands, itself among them, in the order of their tabs: its
    /// place's, or while the desk shows one place at a time, every place's.
    fn row(&self, instance: u64) -> Vec<u64> {
        let shows_every_place = self.shows_every_place();
        let places = self.split.places().into_iter();
        let here = places.filter(|place| !shows_every_place | place.holds(instance));
        here.flat_map(Place::held).copied().collect()
    }

    /// The row of the pane at `index`, of the panes that are on the desk.
    pub(crate) fn tabs(&self, index: usize) -> Vec<usize> {
        let instance = self.panes.get(index).map(|pane| pane.instance);
        let row = instance.map_or(Vec::new(), |instance| self.row(instance));
        row.into_iter()
            .filter_map(|instance| self.index_of(instance))
            .filter(|&index| self.on_the_desk(index))
            .collect()
    }

    pub(crate) fn covered(&self, index: usize) -> bool {
        !self.shown().contains(&index)
    }

    /// Where each pane that shows stands on the desk, whatever stands over its top.
    pub(crate) fn placed(&self) -> Vec<(usize, Frame)> {
        let Some((desk, seen)) = self.whole().zip(self.seen()) else {
            return Vec::new();
        };
        seen.frames(desk, &|instance| self.least(instance))
            .into_iter()
            .filter_map(|(instance, frame)| Some((self.index_of(instance)?, frame)))
            .collect()
    }

    /// What is seen of each pane that shows, from the page's own corner.
    pub(crate) fn frames(&self) -> Vec<(usize, Frame)> {
        let placed = self.placed().into_iter();
        placed
            .map(|(index, frame)| (index, frame.under(self.over)))
            .collect()
    }

    pub(crate) fn frame(&self, index: usize) -> Option<Frame> {
        let mut frames = self.frames().into_iter();
        frames.find_map(|(at, frame)| (at == index).then_some(frame))
    }

    /// The room the pane has where it stands, or would have were it the one its place shows.
    pub(crate) fn room(&self, index: usize) -> Option<Frame> {
        let instance = self.panes.get(index)?.instance;
        let place = self.split.place(instance);
        let mut frames = self.frames().into_iter();
        let its_place =
            frames.find(|&(at, _)| place.is_some_and(|it| it.holds(self.panes[at].instance)));
        its_place.map(|(_, frame)| frame).or_else(|| self.page())
    }

    /// The lines a person can take hold of: none while the desk shows less than its split.
    pub(crate) fn lines(&self) -> Vec<Line> {
        let stands_whole = !self.unread & self.seen().is_some_and(|seen| seen.is_shared());
        let Some(desk) = self.whole().filter(|_| stands_whole) else {
            return Vec::new();
        };
        let lines = self.split.lines(desk, &|instance| self.least(instance));
        let seen = |line: Line| Line {
            at: line.at.under(self.over),
            ..line
        };
        lines.into_iter().map(seen).collect()
    }

    /// Whether the pane with the keys stands alone on a desk that is split; none where there is no other place to show.
    pub(crate) fn stands_alone(&self) -> Option<bool> {
        let is_split = self.every_place().is_some_and(|all| all.is_shared());
        (is_split & self.all_fits()).then_some(self.alone)
    }

    /// What goes round the pane with the keys where another shows beside it: it takes the lines they share, and
    /// where the desk ends the pane's own edge.
    pub(crate) fn round_the_keys(&self) -> Option<Frame> {
        let is_beside_another = self.stands_alone() == Some(false);
        let pane = self.front().filter(|_| is_beside_another)?;
        Some(self.frame(pane)?.with_its_lines(self.page()?))
    }

    /// Where what is carried opens, let go at `point` of the page.
    pub(crate) fn landing(
        &self,
        point: (f32, f32),
        moving: Moving,
        tab_at: TabAt,
    ) -> Option<Landing> {
        self.pointed_at(point, moving, tab_at)
            .map(|spot| spot.landing)
    }

    fn pointed_at(&self, point: (f32, f32), moving: Moving, tab_at: TabAt) -> Option<Spot> {
        let page = self.page().filter(|page| page.holds(point))?;
        let frames = self.frames();
        if frames.is_empty() {
            return Some(self.spot(Landing::default(), false, page));
        }
        let (index, frame) = frames.into_iter().find(|(_, frame)| {
            let reach = Frame {
                w: frame.w + LINE,
                h: frame.h + LINE,
                ..*frame
            };
            reach.holds(point)
        })?;
        let shown = self.panes[index].instance;
        let to = |side| Landing {
            at: Some(shown),
            side,
            ..Landing::default()
        };
        let (strip, body) = frame.strip_and_body();
        let is_on_the_strip = strip.holds(point);
        let its_own_row = (self.carried_in_its_row(to(None), moving)).filter(|_| is_on_the_strip);
        let along_it = its_own_row.and_then(|own| Some((own, tab_at(shown, point.0)?)));
        let spot = match along_it {
            Some((own, (tab, over))) => Spot {
                landing: Landing {
                    in_place_of: Some(tab).filter(|&tab| tab != own),
                    ..to(None)
                },
                over,
                becomes: Becomes::OneOfItsRow,
            },
            None => {
                let side = || body.side_at(point, |side| self.takes(to(Some(side)), moving));
                let side = (!is_on_the_strip).then(side).flatten();
                self.spot(to(side), is_on_the_strip, page)
            }
        };
        Some(spot).filter(|spot| self.takes(spot.landing, moving))
    }

    /// The pane carried, where the strip of the pane `landing` is at has its tab among others.
    fn carried_in_its_row(&self, landing: Landing, moving: Moving) -> Option<u64> {
        let Moving::Pane(instance) = moving else {
            return None;
        };
        let has_others = || self.row(instance).len() > 1;
        (self.is_a_tab_at(instance, landing) && has_others()).then_some(instance)
    }

    /// What a person carrying something over the desk is shown at `point` of the page, which may be past its
    /// edges: the room it would take, else the nearest it could, and the other sides and strips it could go to.
    pub(crate) fn offer(&self, point: (f32, f32), moving: Moving, tab_at: TabAt) -> Option<Offer> {
        let page = self.page()?;
        let landing = self.pointed_at(point, moving, tab_at);
        let nearest = landing.or_else(|| self.pointed_at(page.nearest_to(point), moving, tab_at));
        let everywhere = || Side::EVERY.map(Some).into_iter().chain([None]);
        let shown = (self.frames().into_iter()).map(|(index, _)| self.panes[index].instance);
        let every = shown.flat_map(|at| {
            everywhere().map(move |side| Landing {
                at: Some(at),
                side,
                ..Landing::default()
            })
        });
        let others = every.filter(|&other| {
            let is_there =
                |spot: Spot| (spot.landing.at, spot.landing.side) == (other.at, other.side);
            let takes_it =
                self.takes(other, moving) || self.carried_in_its_row(other, moving).is_some();
            !nearest.is_some_and(is_there) && takes_it
        });
        Some(Offer {
            landing: landing.and_then(|spot| {
                let over = match spot.becomes.is_on_a_strip() {
                    true => spot.over,
                    false => self.room_at(spot.landing, moving)?,
                };
                Some(Spot { over, ..spot })
            }),
            nearest,
            others: others
                .map(|other| self.spot(other, other.side.is_none(), page))
                .collect(),
        })
    }

    fn spot(&self, landing: Landing, is_on_a_strip: bool, page: Frame) -> Spot {
        let index = landing.at.and_then(|at| self.index_of(at));
        let frame = index.and_then(|index| self.frame(index));
        let (strip, body) = frame.map_or((page, page), |frame| frame.strip_and_body());
        let shows = index.is_some_and(|index| !self.panes[index].is_empty());
        let (becomes, over) = match (shows & landing.side.is_none(), is_on_a_strip) {
            (true, true) => (Becomes::Tab { on_the_strip: true }, strip),
            (true, false) => (
                Becomes::Tab {
                    on_the_strip: false,
                },
                body,
            ),
            (false, _) => (Becomes::Place, body),
        };
        Spot {
            landing,
            over,
            becomes,
        }
    }

    /// Whether the pane is a tab there already, so let go there it is only turned to.
    pub(crate) fn is_a_tab_at(&self, instance: u64, landing: Landing) -> bool {
        let goes_elsewhere = landing.side.is_some() | landing.in_place_of.is_some();
        let at = landing.at.filter(|_| !goes_elsewhere);
        at.is_some_and(|at| self.row(at).contains(&instance))
    }

    /// The desk once what is carried is let go there.
    fn let_go(&self, landing: Landing, moving: Moving) -> Option<Layout> {
        let mut after = self.clone();
        match moving {
            Moving::Pane(instance) => after.put(self.index_of(instance)?, landing),
            Moving::New(least) => {
                after.settle_on_what_is_seen();
                let pane = Pane {
                    least,
                    ..Pane::new(Content::Empty)
                };
                after.land_new(pane, landing);
            }
        }
        Some(after)
    }

    fn takes(&self, landing: Landing, moving: Moving) -> bool {
        let stays = match (moving, landing.at) {
            (Moving::Pane(instance), Some(at)) if at == instance => {
                landing.in_place_of.is_none() & !self.leaves_one_behind(at, landing.side)
            }
            _ => false,
        };
        let has_room = || {
            let after = self.let_go(landing, moving);
            after.is_some_and(|after| after.all_fits())
        };
        !stays && (landing.side.is_none() || has_room())
    }

    fn leaves_one_behind(&self, instance: u64, side: Option<Side>) -> bool {
        let shares_its_place = self
            .split
            .place(instance)
            .is_some_and(|place| place.held().len() > 1);
        side.is_some() & shares_its_place
    }

    /// The room what is let go there takes, from the page's own corner.
    fn room_at(&self, landing: Landing, moving: Moving) -> Option<Frame> {
        let after = self.let_go(landing, moving)?;
        after.frame(after.focused)
    }

    pub(crate) fn program_shown(&self) -> Option<&'static str> {
        let focused = self.panes.get(self.focused).filter(|pane| pane.is_view());
        let shown = || {
            let shown = self.tops().into_iter().map(|index| &self.panes[index]);
            let views = shown.chain(&self.panes);
            views.into_iter().find(|pane| pane.is_view())
        };
        focused.or_else(shown).and_then(Pane::program)
    }

    pub(crate) fn clear(&mut self) {
        *self = Self {
            desk: self.desk,
            unread: self.unread,
            over: self.over,
            ..Self::default()
        };
    }

    pub(crate) fn restored(
        panes: Vec<Pane>,
        split: Split,
        focused: usize,
        alone: bool,
        desk: Option<(f32, f32)>,
    ) -> Self {
        let instances: Vec<u64> = panes.iter().map(|pane| pane.instance).collect();
        let focused = focused.min(panes.len().saturating_sub(1));
        let mut split = split.of(&instances);
        if let Some(&front) = instances.get(focused) {
            split.turn_to(front);
        }
        Self {
            focused,
            alone: alone && split.is_shared(),
            split,
            panes,
            desk,
            over: 0.,
            initialized: true,
            unread: false,
        }
    }

    fn keys(&self) -> Option<u64> {
        self.panes.get(self.focused).map(|pane| pane.instance)
    }

    fn give_keys(&mut self, instance: u64) {
        self.focused = self.index_of(instance).unwrap_or(0);
    }

    pub(crate) fn select(&mut self, content: impl Into<Content>) -> bool {
        let content = content.into();
        let focused = self.panes.get(self.focused);
        if focused.is_some_and(|pane| pane.content == content) {
            return false;
        }
        if let Some(index) = self.panes.iter().position(|pane| pane.content == content) {
            return self.focus(index);
        }
        self.load(content);
        true
    }

    pub(crate) fn pane_taking(&self, content: Content, seat: Seat<'_>) -> Option<(usize, &Pane)> {
        let place = match seat {
            Seat::Any | Seat::Root => None,
            Seat::Item(_) => Some(self.split.place(self.keys()?)?),
        };
        self.panes.iter().enumerate().find(|(_, pane)| {
            seat.takes(pane, content) && place.is_none_or(|place| place.holds(pane.instance))
        })
    }

    pub(crate) fn open(&mut self, content: impl Into<Content>, seat: Seat<'_>) -> bool {
        let content = content.into();
        if self.front_pane().is_some_and(Pane::is_empty) {
            self.load(content);
        } else if let Some((index, _)) = self.pane_taking(content, seat) {
            let changed = self.focus(index);
            if !matches!(seat, Seat::Item(_)) {
                return changed;
            }
        } else {
            self.another(content);
        }
        if let Seat::Item(item) = seat {
            self.panes[self.focused].opened_for = Some(item.to_owned());
        }
        true
    }

    /// `content` where the pane with the keys was.
    pub(crate) fn load(&mut self, content: impl Into<Content>) {
        self.stand_in(Pane::new(content));
    }

    fn stand_in(&mut self, mut pane: Pane) {
        let Some(index) = self.front() else {
            self.split.put_next(self.keys(), pane.instance);
            self.panes.push(pane);
            self.focused = self.panes.len() - 1;
            return;
        };
        let current = &mut self.panes[index];
        self.split.rename(current.instance, pane.instance);
        pane.text_size = current.text_size;
        *current = pane;
        self.focused = index;
    }

    /// The keys to the next place, or on a desk that is one place, to its next tab.
    pub(crate) fn cycle(&mut self, forward: bool) -> bool {
        let tops = self.tops();
        let row = match tops.len() > 1 {
            true => tops,
            false => self.front_tabs(),
        };
        self.step_along(row, forward)
    }

    /// The keys to the next tab where the pane that has them stands, or where it is the only one, to the next place.
    pub(crate) fn turn(&mut self, forward: bool) -> bool {
        self.step_along(self.turned_through(), forward)
    }

    /// The keys to the tab so many after the first of what `turn` goes through.
    pub(crate) fn turn_to_nth(&mut self, nth: usize) -> bool {
        let row = self.turned_through();
        row.get(nth).is_some_and(|&index| self.focus(index))
    }

    /// The keys to the place so many after the first, as `cycle` goes round them.
    pub(crate) fn go_to_nth(&mut self, nth: usize) -> bool {
        let tops = self.tops();
        tops.get(nth).is_some_and(|&index| self.focus(index))
    }

    /// What the places on that side of the one with the keys show, from the left and from the top, as they
    /// stand in the split whether or not the desk shows them all now.
    pub(crate) fn beside_the_front(&self, side: Side) -> Vec<u64> {
        let (Some(desk), Some(split), Some(front)) =
            (self.whole(), self.every_place(), self.front_pane())
        else {
            return Vec::new();
        };
        let frames = split.frames(desk, &|instance| self.least(instance));
        let own = frames.iter().find(|(at, _)| *at == front.instance);
        let meets = |other: &Frame| own.is_some_and(|(_, own)| own.meets(side, other));
        let there = frames.iter().filter(|(_, frame)| meets(frame));
        there.map(|(instance, _)| *instance).collect()
    }

    /// The pane's place in what `turn_to_nth` counts.
    pub(crate) fn nth(&self, index: usize) -> Option<usize> {
        let row = self.turned_through();
        row.into_iter().position(|at| at == index)
    }

    fn turned_through(&self) -> Vec<usize> {
        let tabs = self.front_tabs();
        match tabs.len() > 1 {
            true => tabs,
            false => self.tops(),
        }
    }

    pub(crate) fn front_tabs(&self) -> Vec<usize> {
        let front = self.front();
        front.map_or(Vec::new(), |front| self.tabs(front))
    }

    fn step_along(&mut self, row: Vec<usize>, forward: bool) -> bool {
        let front = self.front();
        let Some(at) = row.iter().position(|&index| Some(index) == front) else {
            return false;
        };
        let next = match forward {
            true => at + 1,
            false => at + row.len() - 1,
        };
        let to = row[next % row.len()];
        (Some(to) != front) && self.focus(to)
    }

    /// `content` in a pane of its own over the one with the keys, its tab next to that one's.
    pub(crate) fn another(&mut self, content: impl Into<Content>) {
        let pane = Pane::new(content);
        let finds_nothing = self.unread && pane.is_empty();
        if finds_nothing {
            return;
        }
        self.insert(pane, self.focused + 1);
    }

    fn insert(&mut self, pane: Pane, index: usize) {
        self.split.put_next(self.keys(), pane.instance);
        let index = index.min(self.panes.len());
        self.panes.insert(index, pane);
        self.focused = index;
    }

    /// `program` in a pane of its own, over the one with the keys or behind the one that asked. The person's
    /// own opening fills an empty pane they are in.
    pub(crate) fn open_new(
        &mut self,
        program: &'static str,
        opened_for: Option<String>,
        beside: Option<u64>,
        in_front: bool,
    ) -> u64 {
        let asking = beside.and_then(|instance| self.index_of(instance));
        let index = asking.unwrap_or(self.focused) + 1;
        let pane = Pane {
            opened_for,
            ..Pane::new(program)
        };
        let instance = pane.instance;
        let waits_empty = self.front_pane().is_some_and(Pane::is_empty);
        if in_front && asking.is_none() && waits_empty {
            self.stand_in(pane);
            return instance;
        }
        let kept = self.keys().filter(|_| !in_front);
        let Some(kept) = kept else {
            self.insert(pane, index);
            return instance;
        };
        let place = beside.filter(|_| asking.is_some()).unwrap_or(kept);
        self.split.put_last(Some(place), instance);
        self.panes.insert(index, pane);
        self.give_keys(kept);
        instance
    }

    /// `program` to the right of the pane with the keys, which keeps them: a tab of the pane `onto` that stands
    /// there, else in a place of its own, else, where none `least` wide has room, a tab behind the one with the
    /// keys. On a desk that shows nothing it is all of it.
    pub(crate) fn open_aside(
        &mut self,
        program: &'static str,
        opened_for: Option<String>,
        onto: Option<u64>,
        least: f32,
    ) -> u64 {
        let read = self.front_pane().filter(|pane| !pane.is_empty());
        let Some(read) = read.map(|pane| pane.instance) else {
            return self.open_new(program, opened_for, None, true);
        };
        let tab = onto.map(|at| Landing {
            at: Some(at),
            ..Landing::default()
        });
        let split = Landing {
            at: Some(read),
            side: Some(Side::Right),
            ..Landing::default()
        };
        let mut landings = tab.into_iter().chain([split]);
        if let Some(landing) = landings.find(|it| self.takes(*it, Moving::New(least))) {
            let opened = self.open_at(program, opened_for, landing);
            self.give_keys(read);
            return opened;
        }
        let is_it = |pane: &Pane| shows(pane, program.into(), opened_for.as_deref());
        let tabs = self.front_tabs().into_iter();
        let covered = tabs
            .map(|index| &self.panes[index])
            .find(|pane| (pane.instance != read) & is_it(pane))
            .map(|pane| pane.instance);
        match covered {
            Some(covered) => covered,
            None => self.open_new(program, opened_for, Some(read), false),
        }
    }

    /// `content` where `landing` says, with the keys, showing `opened_for` or its root. A pane of it covered
    /// by another is brought out for it, which changes no place on the desk; one in sight stays where it is,
    /// and a second opens. So the room it takes is what `offer` showed, whatever is open already.
    pub(crate) fn open_at(
        &mut self,
        content: impl Into<Content>,
        opened_for: Option<String>,
        landing: Landing,
    ) -> u64 {
        self.settle_on_what_is_seen();
        let content = content.into();
        let shows = |pane: &Pane| shows(pane, content, opened_for.as_deref());
        let at = landing.at.and_then(|at| self.index_of(at));
        let onto_itself = at.filter(|&at| landing.side.is_none() & shows(&self.panes[at]));
        if let Some(index) = onto_itself {
            self.focus(index);
            return self.panes[index].instance;
        }
        let tops = self.tops();
        let mut others = (0..self.panes.len()).filter(|index| Some(*index) != at);
        let covered = others.find(|index| !tops.contains(index) & shows(&self.panes[*index]));
        let Some(covered) = covered else {
            let pane = Pane {
                opened_for,
                ..Pane::new(content)
            };
            return self.land_new(pane, landing);
        };
        self.put(covered, landing);
        self.panes[self.focused].instance
    }

    fn land_new(&mut self, pane: Pane, landing: Landing) -> u64 {
        let instance = pane.instance;
        self.panes.push(pane);
        self.land(instance, landing);
        instance
    }

    /// The pane at `index` where `landing` says, with the keys. Let go in the middle of a pane whose strip has
    /// its tab, it is shown there.
    pub(crate) fn put(&mut self, index: usize, landing: Landing) {
        let Some(instance) = self.panes.get(index).map(|pane| pane.instance) else {
            return;
        };
        let lands_on_itself = landing.at == Some(instance);
        let stays_where_it_is = match landing.side {
            Some(side) => lands_on_itself & !self.leaves_one_behind(instance, Some(side)),
            None => self.is_a_tab_at(instance, landing),
        };
        if stays_where_it_is {
            self.focus(index);
            return;
        }
        self.settle_on_what_is_seen();
        if let Some(tab) = landing.in_place_of {
            self.split.put_in_place_of(tab, instance);
            self.give_keys(instance);
            return;
        }
        let place = self.split.place(instance).map(Place::held);
        let left = place.and_then(|held| held.iter().find(|&&other| other != instance).copied());
        self.split.take(instance);
        let at = match lands_on_itself {
            true => left,
            false => landing.at,
        };
        self.land(instance, Landing { at, ..landing });
    }

    fn land(&mut self, instance: u64, landing: Landing) {
        let at = landing.at.filter(|&at| self.split.place(at).is_some());
        match at.zip(landing.side) {
            Some((at, side)) => self.split.halve(at, side, instance),
            None => self.split.put_next(at.or(self.keys()), instance),
        }
        let covers = at.filter(|_| landing.side.is_none());
        let covered = covers.and_then(|at| self.index_of(at));
        let covers_an_empty_one = covered.filter(|&index| self.panes[index].is_empty());
        if let Some(index) = covers_an_empty_one {
            self.split.take(self.panes[index].instance);
            self.panes.remove(index);
        }
        self.give_keys(instance);
    }

    /// A split kept behind the pane that stands alone is let go: what is done next is done to what is seen.
    fn settle_on_what_is_seen(&mut self) {
        let front = self.front_pane().map(|pane| pane.instance);
        if let Some(front) = front.filter(|_| self.alone) {
            self.split.join(front);
            self.alone = false;
            self.give_keys(front);
        }
    }

    /// The pane with the keys one step to that side: a tab of the pane `onto` that stands there, else out of
    /// the place it shares into one of its own on that side of it, else to that side of the desk.
    pub(crate) fn carry(&mut self, side: Side, onto: Option<u64>) {
        let Some((index, front)) = self.front().zip(self.front_pane()) else {
            return;
        };
        let instance = front.instance;
        let onto = onto.map(|at| Landing {
            at: Some(at),
            ..Landing::default()
        });
        let out = Landing {
            at: Some(instance),
            side: Some(side),
            ..Landing::default()
        };
        let leaves_others = self.leaves_one_behind(instance, out.side);
        match onto.or(leaves_others.then_some(out)) {
            None => self.stand_at_the_edge(side),
            Some(landing) if self.takes(landing, Moving::Pane(instance)) => {
                self.put(index, landing)
            }
            Some(_) => {}
        }
    }

    /// The pane with the keys at that side of the desk, the rest beside it, or an empty pane where there is
    /// nothing else.
    fn stand_at_the_edge(&mut self, side: Side) {
        let Some(front) = self.front_pane() else {
            return;
        };
        let (instance, is_empty) = (front.instance, front.is_empty());
        let before = self.clone();
        self.settle_on_what_is_seen();
        if self.split.is_at_the_edge(side, instance) {
            return;
        }
        self.split.take(instance);
        let mut beside = self.split.places().into_iter();
        let nothing_beside = beside.all(|place| place.held().is_empty());
        let finds_nothing = self.unread | is_empty;
        if nothing_beside && finds_nothing {
            *self = before;
            return;
        }
        self.give_keys(instance);
        if nothing_beside {
            self.insert(Pane::new(Content::Empty), self.focused + 1);
        }
        self.split.at_the_edge(side, instance);
        if !self.all_fits() {
            *self = before;
        }
    }

    pub(crate) fn toggle_alone(&mut self, index: usize) {
        self.focus(index);
        self.alone = self.stands_alone().is_some_and(|alone| !alone);
    }

    /// The `line`th line taken to `at`, from the page's own corner.
    pub(crate) fn move_line(&mut self, line: usize, at: f32) {
        let Some((desk, held)) = self.whole().zip(self.lines().get(line).copied()) else {
            return;
        };
        let at = match held.axis {
            Axis::Across => at,
            Axis::Down => at + self.over,
        };
        let mut split = std::mem::take(&mut self.split);
        split.move_line(desk, line, at, &|instance| self.least(instance));
        self.split = split;
    }

    /// The line of the place with the keys taken `by` to that side.
    pub(crate) fn size(&mut self, side: Side, by: f32) {
        let axis = side.axis();
        let front = self.front_pane().map(|pane| pane.instance);
        let line = front.and_then(|front| self.split.line_of(front, axis));
        let Some((line, drawn)) = line.and_then(|line| Some((line, *self.lines().get(line)?)))
        else {
            return;
        };
        let stands = drawn.at.start(axis);
        let to = match side.leads() {
            true => stands - by,
            false => stands + by,
        };
        self.move_line(line, to);
    }

    pub(crate) fn even_out(&mut self, line: usize) {
        if let Some(desk) = self.whole() {
            let mut split = std::mem::take(&mut self.split);
            split.even_out(desk, line, &|instance| self.least(instance));
            self.split = split;
        }
    }

    /// The keys to the pane at `index`, shown in the place it stands in.
    pub(crate) fn focus(&mut self, index: usize) -> bool {
        let Some(instance) = self.panes.get(index).map(|pane| pane.instance) else {
            return false;
        };
        let before = (self.focused, self.split.clone());
        self.split.turn_to(instance);
        self.focused = index;
        before != (self.focused, self.split.clone())
    }

    /// The pane at `index` gone. Where it had the keys they go to the tab before its own, or after it where it
    /// was the first; where it had none beside it, to the place before.
    pub(crate) fn close(&mut self, index: usize) -> Option<Pane> {
        let instance = self.panes.get(index)?.instance;
        let kept = self.keys().filter(|_| self.focused != index);
        let next = kept.or_else(|| self.beside(instance));
        self.split.take(instance);
        let pane = self.panes.remove(index);
        if let Some(next) = next {
            self.split.turn_to(next);
        }
        self.give_keys(next.unwrap_or_default());
        self.alone &= self.split.is_shared();
        Some(pane)
    }

    pub(crate) fn close_tabs(&mut self, index: usize) {
        let tabs = self.tabs(index).into_iter();
        let tabs: Vec<u64> = tabs.map(|index| self.panes[index].instance).collect();
        for instance in tabs {
            self.index_of(instance).and_then(|index| self.close(index));
        }
    }

    fn beside(&self, instance: u64) -> Option<u64> {
        let row = self.row(instance);
        let places = self.split.places().into_iter();
        let shown = places.filter_map(|place| match place.holds(instance) {
            true => Some(instance),
            false => place.shown(),
        });
        neighbour(&row, instance).or_else(|| neighbour(&shown.collect::<Vec<_>>(), instance))
    }

    pub(crate) fn popin(&mut self, pane: Pane) {
        self.insert(pane, self.panes.len());
    }

    pub(crate) fn popin_behind(&mut self, pane: Pane) {
        let read = self.front_pane().filter(|read| !read.is_empty());
        let Some(read) = read.map(|read| read.instance) else {
            return self.popin(pane);
        };
        self.split.put_last(Some(read), pane.instance);
        self.panes.push(pane);
        self.give_keys(read);
    }

    /// `instance` was handed a route. A pane opened for it waits for the name of what its view goes to; one whose
    /// view has spoken keeps what it goes by until that view says otherwise.
    pub(crate) fn handed_a_route(&mut self, instance: u64) {
        let mut opened = self
            .panes
            .iter_mut()
            .filter(|pane| pane.name == Name::Unsaid);
        if let Some(pane) = opened.find(|pane| pane.instance == instance) {
            pane.name = Name::OnItsWay;
        }
    }

    pub(crate) fn say_title(&mut self, instance: u64, title: String) {
        let pane = self.panes.iter_mut().find(|pane| pane.instance == instance);
        if let Some(pane) = pane {
            let is_at_a_thing = pane.name == Name::OnItsWay || pane.showing.is_some();
            if pane.title.is_none() && is_at_a_thing {
                pane.name = Name::Out;
            }
            let held = pane.title.as_deref().unwrap_or_default();
            pane.title_said = (title != held).then_some(title);
        }
    }

    pub(crate) fn turned(&mut self, instance: u64) {
        let mut pane = self.panes.iter_mut().find(|pane| pane.instance == instance);
        if let Some(pane) = &mut pane
            && pane.name == Name::Unsaid
        {
            pane.name = Name::Settled;
        }
        let Some(settled) = pane.filter(|pane| !pane.awaits_item) else {
            return;
        };
        if let Some(title) = settled.title_said.take() {
            settled.takes_title(Some(title));
        }
        settled.keeps_its_title();
    }

    pub(crate) fn came(&mut self, instance: u64) {
        let mut on_their_way = self
            .panes
            .iter_mut()
            .filter(|pane| pane.name == Name::OnItsWay);
        if let Some(pane) = on_their_way.find(|pane| pane.instance == instance) {
            pane.name = Name::Settled;
        }
    }

    pub(crate) fn stopped(&mut self, instance: u64) {
        let pane = self.panes.iter_mut().find(|pane| pane.instance == instance);
        if let Some(pane) = pane {
            pane.name = Name::Settled;
        }
    }

    #[cfg(test)]
    pub(crate) fn set_title(&mut self, instance: u64, title: Option<String>) -> bool {
        let pane = self.panes.iter_mut().find(|pane| pane.instance == instance);
        pane.is_some_and(|pane| pane.takes_title(title))
    }

    pub(crate) fn set_text_size(&mut self, instance: u64, text_size: Option<TextSize>) -> bool {
        match self.panes.iter_mut().find(|pane| pane.instance == instance) {
            Some(pane) if pane.text_size != text_size => {
                pane.text_size = text_size;
                true
            }
            _ => false,
        }
    }

    pub(crate) fn set_showing(&mut self, instance: u64, showing: Option<String>) -> bool {
        let showing = showing.filter(|showing| !showing.is_empty());
        let mut pane = self.panes.iter_mut().find(|pane| pane.instance == instance);
        if let Some(pane) = &mut pane
            && (pane.name == Name::OnItsWay || showing.is_none())
        {
            pane.name = Name::Settled;
        }
        match pane {
            Some(pane) if pane.showing != showing => {
                let went_elsewhere = pane.showing.is_some();
                if went_elsewhere {
                    pane.opened_for = None;
                }
                pane.showing = showing;
                pane.awaits_item = true;
                true
            }
            _ => false,
        }
    }

    pub(crate) fn names_what_it_opened(&mut self, instance: u64, item: String) {
        let mut panes = self.panes.iter_mut();
        let pane = panes.find(|pane| pane.instance == instance);
        if let Some(pane) = pane.filter(|pane| pane.opened_for.is_some()) {
            pane.opened_for = (!item.is_empty()).then_some(item);
        }
    }

    pub(crate) fn set_item(&mut self, instance: u64, item: Option<String>) -> bool {
        let item = item.filter(|item| !item.is_empty());
        match self.panes.iter_mut().find(|pane| pane.instance == instance) {
            Some(pane) if pane.awaits_item | (pane.item != item) | pane.opened_for.is_some() => {
                pane.opened_for = None;
                if item.is_none() && pane.title.is_none() {
                    pane.name = Name::Settled;
                }
                pane.item = item;
                pane.awaits_item = false;
                true
            }
            _ => false,
        }
    }
}

/// The one before `instance`, or after it where it is the first.
fn neighbour(row: &[u64], instance: u64) -> Option<u64> {
    let at = row.iter().position(|&other| other == instance)?;
    let before = at.checked_sub(1);
    row.get(before.unwrap_or(at + 1)).copied()
}

#[cfg(test)]
mod tests;
