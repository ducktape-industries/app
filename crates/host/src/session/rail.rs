//! The programs the bar lists, each by the name its view gives itself, and
//! each view's unread count. The rows are read off the roster once per
//! change a loader thread, a seat coming or going, or a retry reports on the
//! roster's channel, never at a draw, and at once as the network is left
//! (the session empties the roster then); the badges come from each view's
//! `Intent::Badge` (`Seats`), and go when the network is left.
use super::{Session, SessionEvent};
use crate::runtime::{
    Door, Link, Names, Network, ProgramList, RailRow, Roster, Ships, SidebarSays, SpotlightOffer,
};
use crate::shortcuts::Hears;
use ducktape_locale::{Phrase, Tongue, Words, phrase};
use futures::StreamExt as _;
use futures::channel::mpsc::UnboundedReceiver;
use gpui_kit::{App, AssetSource, Context, Entity, Subscription, Task, WeakEntity};
use resource_path::ResourcePath;
use std::collections::BTreeMap;
use std::sync::Arc;
use view_wire::manifest;

impl ProgramList {
    /// The read of the programs failed, and no read has listed them since.
    pub fn unread(self) -> bool {
        !matches!(self, Self::Coming | Self::Read)
    }

    /// What stands in the programs' place says the connection: that there is none, or that it is tried again.
    pub fn says_away(self, link: &super::Link) -> bool {
        match self {
            Self::Unreached | Self::AskedAgain => true,
            Self::Mismatched | Self::Unread => link.given_up(),
            Self::Coming | Self::Read => false,
        }
    }

    /// Why `network`'s programs are not listed over `link`, then what comes next. A shell says it once, in
    /// the programs' place, with Try again: the node reached for again, and the programs read again.
    pub fn why(self, network: &str, link: &super::Link, t: Tongue) -> Option<(Words, Words)> {
        Some(match self {
            Self::Coming | Self::AskedAgain | Self::Read => return None,
            _ if self.says_away(link) => link.away(network, t),
            Self::Mismatched => (
                t.says(
                    format!("The program list does not match {network}'s record"),
                    format!("프로그램 목록이 {network}의 기록과 맞지 않습니다"),
                ),
                t.says(
                    "It is not used, and is read again by itself.",
                    "쓰지 않고 저절로 다시 읽습니다.",
                ),
            ),
            Self::Unreached | Self::Unread => (
                t.says(
                    "The program list could not be read",
                    "프로그램 목록을 읽지 못했습니다",
                ),
                t.says("It is read again by itself.", "저절로 다시 읽습니다."),
            ),
        })
    }
}

/// What a network's own row in Settings opens. The network's settings, its logo among them, are the
/// validators' view: all of it where that view has no door of its own, else the place `route` it names
/// for them. A network from before either has only its logo's page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetworkPage {
    Settings {
        program: &'static str,
        route: Option<&'static str>,
    },
    Logo(&'static str),
}

/// The page of the computer the app runs on, a place the view of the network's computers names: what
/// each program may do on this computer, and what its owner allows there, is switched on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnComputerPage {
    pub program: &'static str,
    pub route: &'static str,
}

/// Whether the network in hand has such a page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OwnComputer {
    /// The view that would name it is not read yet.
    #[default]
    Unread,
    /// It has none, as a network from before there was one.
    Nowhere,
    At(OwnComputerPage),
}

impl OwnComputer {
    pub fn page(self) -> Option<OwnComputerPage> {
        match self {
            OwnComputer::At(page) => Some(page),
            OwnComputer::Unread | OwnComputer::Nowhere => None,
        }
    }
}

/// The route of the place a view names for the network's settings (`view_wire::manifest::Place`).
const SETTINGS: &str = "settings";
const THIS_COMPUTER: &str = "this-computer";

impl NetworkPage {
    pub fn program(self) -> &'static str {
        match self {
            Self::Settings { program, .. } | Self::Logo(program) => program,
        }
    }

    pub fn route(self) -> Option<&'static str> {
        match self {
            Self::Settings { route, .. } => route,
            Self::Logo(_) => None,
        }
    }

    pub fn title(self, t: Tongue) -> Words {
        match self {
            Self::Settings { .. } => t.says("Network settings", "네트워크 설정"),
            Self::Logo(_) => t.says("Logo", "로고"),
        }
    }

    pub fn holds(self, t: Tongue) -> Option<Words> {
        match self {
            Self::Settings { .. } => None,
            Self::Logo(_) => Some(t.says(
                "The picture everyone on this network sees.",
                "이 네트워크의 모두에게 보이는 그림입니다.",
            )),
        }
    }

    pub fn opens(self, t: Tongue) -> Words {
        match self {
            Self::Settings { .. } => t.says("Open network settings", "네트워크 설정 열기"),
            Self::Logo(_) => t.says("Open network logo", "네트워크 로고 열기"),
        }
    }
}

fn view_at<'a>(rows: &'a [RailRow], roles: &abi::Roles, role: &str) -> Option<&'a RailRow> {
    let program = roles.bound(role).ok()?;
    rows.iter()
        .find(|row| row.program == program && row.ships == Ships::View)
}

fn network_page(
    rows: &[RailRow],
    roles: &abi::Roles,
    names_settings: impl Fn(&str) -> bool,
) -> Option<NetworkPage> {
    let validators = view_at(rows, roles, abi::role::VALIDATORS);
    let settings = validators.and_then(|row| {
        let route = names_settings(row.program).then_some(SETTINGS);
        let is_all_of_it = row.door == Door::LinksOnly;
        let program = row.program;
        (is_all_of_it || route.is_some()).then_some(NetworkPage::Settings { program, route })
    });
    let logo = || view_at(rows, roles, "profile").map(|row| NetworkPage::Logo(row.program));
    settings.or_else(logo)
}

/// `names_this_computer` answers none of a view not read yet.
fn own_computer(
    rows: &[RailRow],
    roles: &abi::Roles,
    names_this_computer: impl Fn(&str) -> Option<bool>,
) -> OwnComputer {
    let halo = roles.bound(abi::role::HALO).ok();
    let row = halo.and_then(|program| rows.iter().find(|row| row.program == program));
    let Some(row) = row else {
        return OwnComputer::Nowhere;
    };
    let names = match row.ships {
        Ships::View => names_this_computer(row.program),
        Ships::Nothing => Some(false),
        Ships::Unknown => None,
    };
    match names {
        None => OwnComputer::Unread,
        Some(false) => OwnComputer::Nowhere,
        Some(true) => OwnComputer::At(OwnComputerPage {
            program: row.program,
            route: THIS_COMPUTER,
        }),
    }
}

fn computers_page(rows: &[RailRow], roles: &abi::Roles) -> Option<&'static str> {
    let halo = view_at(rows, roles, abi::role::HALO);
    let page = halo.or_else(|| view_at(rows, roles, abi::role::VALIDATORS));
    page.map(|row| row.program)
}

/// Where the app's own rows about this network lead: read with the rows, from the roles its programs
/// fill and the places their views name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Pages {
    network: Option<NetworkPage>,
    own_computer: OwnComputer,
    computers: Option<&'static str>,
}

impl Pages {
    fn read(network: &Network, roster: &Roster, rows: &[RailRow]) -> Self {
        let Some(roles) = roster.roles() else {
            return Self::default();
        };
        let names = |program: &str, route: &str| {
            let listing = crate::runtime::listing(network, program)?;
            Some(listing.places.iter().any(|place| place.route == route))
        };
        Self {
            network: network_page(rows, &roles, |program| {
                names(program, SETTINGS).unwrap_or(false)
            }),
            own_computer: own_computer(rows, &roles, |program| names(program, THIS_COMPUTER)),
            computers: computers_page(rows, &roles),
        }
    }
}

pub struct Rail {
    rows: Vec<RailRow>,
    pages: Pages,
    spotlights: Vec<SpotlightOffer>,
    start: SidebarSays,
    notices: Option<&'static str>,
    shortcuts: Vec<Hears>,
    badges: BTreeMap<&'static str, i64>,
    roster: Roster,
    list: ProgramList,
    recalls: bool,
    names: Arc<Names>,
    network: Arc<Network>,
    session: WeakEntity<Session>,
    _drain: Task<()>,
    _session: Subscription,
}

fn rows(network: &Network, roster: &Roster, assets: &dyn AssetSource) -> Vec<RailRow> {
    let mut rows = network.rail(roster);
    for row in &mut rows {
        let bundled = !row.icon.is_empty() && matches!(assets.load(&row.icon), Ok(Some(_)));
        if !bundled {
            row.icon.clear();
        }
    }
    rows
}

impl Rail {
    /// The rail of `roster`, read now and again on every message `changes`
    /// brings (a burst read once); its badges cleared and its rows read
    /// again (none) as the network in hand is left, so no link waits on the
    /// channel's next turn to stop naming that network's programs.
    pub fn new(
        network: Arc<Network>,
        roster: Roster,
        mut changes: UnboundedReceiver<()>,
        session: &Entity<Session>,
        cx: &mut Context<Self>,
    ) -> Self {
        let leaving = cx.subscribe(session, |this, _, event: &SessionEvent, cx| {
            if let SessionEvent::LeftNetwork = event {
                this.set_badges(BTreeMap::new(), cx);
                this.refresh(cx);
            }
        });
        let drain = cx.spawn(async move |this, cx| {
            while changes.next().await.is_some() {
                while changes.try_recv().is_ok() {}
                if this.update(cx, |rail, cx| rail.refresh(cx)).is_err() {
                    break;
                }
            }
        });
        let rows = rows(&network, &roster, cx.asset_source().as_ref());
        Self {
            pages: Pages::read(&network, &roster, &rows),
            rows,
            spotlights: network.spotlights(&roster),
            start: network.start(&roster),
            notices: network.notices(&roster),
            shortcuts: network.shortcuts(&roster),
            badges: BTreeMap::new(),
            list: roster.list(),
            recalls: roster.recalls(),
            names: Arc::new(roster.names()),
            roster,
            network,
            session: session.downgrade(),
            _drain: drain,
            _session: leaving,
        }
    }

    /// A link read against the programs the node lists (`Roster::parse_link`).
    pub fn parse_link(&self, link: &str) -> Link {
        self.network.parse_link(&self.roster, link)
    }

    /// Where `link` goes, read against the programs the node lists and
    /// `chain`, the chain in hand. Each shell opens it its own way (the
    /// desktop's desk, the phone's stack).
    pub fn opening(&self, link: &str, chain: &str, cx: &App) -> Opening {
        if crate::backend::holds_access(link) {
            return Opening::Invite;
        }
        let parsed = self.parse_link(link);
        let network_in_hand = self.network_in_hand(cx);
        if let Some(elsewhere) = elsewhere(&parsed, chain) {
            let chain_still_unread = network_in_hand & chain.is_empty();
            return match chain_still_unread {
                true => Opening::Waiting,
                false => elsewhere,
            };
        }
        let gives_contents = |program: &str| self.roster.gives_contents(program);
        let lists = |program: &str| self.lists(program);
        let now = |taken: &str| self.type_now(taken);
        let taker = |taken: &str| crate::runtime::opens::taker(chain, &now(taken), lists, now);
        let read = Read {
            network_in_hand,
            rows: !self.rows.is_empty(),
            manifests: !self.rows.iter().any(RailRow::coming),
            a_node_listed_them: self.list == ProgramList::Read,
        };
        match taken(&parsed, taker) {
            Some(taken) => taken,
            None if waits_for_views(&parsed, read, lists, &gives_contents) => Opening::Waiting,
            None => self.drawn(parsed, chain),
        }
    }

    /// Where a new window on `chain` starts, beside the app's own help: [`Opening::Waiting`] until
    /// the view that names it was read, none where it names nothing.
    pub fn starting(&self, chain: &str, cx: &App) -> Option<Opening> {
        let path = match &self.start {
            SidebarSays::Unread => return Some(Opening::Waiting),
            SidebarSays::Nothing => return None,
            SidebarSays::At(path) => path,
        };
        Some(self.opening(&link_of(chain, path)?, chain, cx))
    }

    fn network_in_hand(&self, cx: &App) -> bool {
        let Some(session) = self.session.upgrade() else {
            return false;
        };
        let state = session.read(cx).get();
        state.connected || state.connecting || !state.chain.is_empty()
    }

    pub fn framing(&self, link: &str, chain: &str) -> Opening {
        let parsed = self.parse_link(link);
        elsewhere(&parsed, chain).unwrap_or_else(|| self.drawn(parsed, chain))
    }

    fn drawn(&self, parsed: Link, chain: &str) -> Opening {
        let lists = |program: &str| self.lists(program);
        let opener = |path: &str| crate::runtime::opens::view_for(chain, path, lists);
        let gives_contents = |program: &str| self.roster.gives_contents(program);
        opening(parsed, lists, opener, &gives_contents)
    }

    fn type_now(&self, taken: &str) -> String {
        match taken.rsplit_once('/') {
            Some((program, kind)) => manifest::taken_type(&self.roster.named(program), kind),
            None => taken.to_owned(),
        }
    }

    /// Whether the node lists `program`.
    pub fn lists(&self, program: &str) -> bool {
        self.roster.lists(program)
    }

    pub fn runs(&self, program: &str) -> bool {
        self.roster.runs(program)
    }

    pub fn network_page(&self) -> Option<NetworkPage> {
        self.pages.network
    }

    pub fn own_computer(&self) -> OwnComputer {
        self.pages.own_computer
    }

    pub fn computers_page(&self) -> Option<&'static str> {
        self.pages.computers
    }

    pub(super) fn slotted(&self) -> Option<&'static str> {
        self.roster.slotted()
    }

    pub(super) fn kept_roles(&self) -> Option<abi::Roles> {
        self.roster.roles()
    }

    pub fn rows(&self) -> &[RailRow] {
        &self.rows
    }

    /// Which program each id names on this network, as the rows were read.
    pub(super) fn names(&self) -> &Arc<Names> {
        &self.names
    }

    /// What this network calls the program it once listed as `program`.
    pub fn now_named(&self, program: &str) -> String {
        self.roster.current(program)
    }

    /// The views of this network a person can pick to lay Spotlight out.
    pub fn spotlights(&self) -> &[SpotlightOffer] {
        &self.spotlights
    }

    /// The program whose view the shell seats as the person's list of notices ([`Network::notices`]),
    /// where the one of `seated` stands now: it stays while the network's programs are on their way.
    pub fn notices(&self, seated: Option<&'static str>) -> Option<&'static str> {
        match seated {
            Some(_) if self.list == ProgramList::Coming => seated,
            _ => self.notices.or(seated),
        }
    }

    pub fn shortcuts(&self) -> &[Hears] {
        &self.shortcuts
    }

    pub fn list(&self) -> ProgramList {
        self.list
    }

    pub fn recalls(&self) -> bool {
        self.recalls
    }

    pub fn unread(&self) -> bool {
        self.rows.is_empty() && self.list.unread()
    }

    /// What stands in the programs' place says how the connection is.
    pub fn says_away(&self, link: &super::Link) -> bool {
        self.rows.is_empty() && self.list.says_away(link)
    }

    /// `link` as a window says it. Where the mark stands: tried while it stands alone, lost while it is over why.
    /// In use: whatever the app leaves by itself is one thing, the node reached for again.
    pub fn link_shown(&self, link: &super::Link) -> super::Link {
        use super::Link;
        let asked_again = self.list == ProgramList::AskedAgain;
        match (self.says_away(link), link) {
            (true, _) if asked_again => Link::Reconnecting,
            (true, Link::Connected | Link::Reconnecting) => Link::Offline,
            (false, Link::Offline) => Link::Reconnecting,
            (false, Link::Down(down)) if !down.waits_for_a_press() => Link::Reconnecting,
            _ => link.clone(),
        }
    }

    /// The person asked for the programs again.
    pub fn ask_again(&mut self, cx: &mut Context<Self>) {
        self.network.ask_again();
        self.refresh(cx);
    }

    /// Each view's unread count.
    pub fn badges(&self) -> &BTreeMap<&'static str, i64> {
        &self.badges
    }

    /// `program`'s unread count; 0 with none.
    pub fn badge(&self, program: &str) -> i64 {
        self.badges.get(program).copied().unwrap_or(0)
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) -> bool {
        let rows = rows(&self.network, &self.roster, cx.asset_source().as_ref());
        let pages = Pages::read(&self.network, &self.roster, &rows);
        let spotlights = self.network.spotlights(&self.roster);
        let start = self.network.start(&self.roster);
        let notices = self.network.notices(&self.roster);
        let shortcuts = self.network.shortcuts(&self.roster);
        let (list, recalls) = (self.roster.list(), self.roster.recalls());
        let names = self.roster.names();
        let unmoved = (&rows, pages, &spotlights, &start, &shortcuts, &names)
            == (
                &self.rows,
                self.pages,
                &self.spotlights,
                &self.start,
                &self.shortcuts,
                &*self.names,
            )
            && (notices, list, recalls) == (self.notices, self.list, self.recalls);
        if unmoved {
            return false;
        }
        (self.rows, self.pages) = (rows, pages);
        (self.spotlights, self.start) = (spotlights, start);
        (self.notices, self.shortcuts) = (notices, shortcuts);
        (self.list, self.recalls) = (list, recalls);
        self.names = Arc::new(names);
        cx.notify();
        true
    }

    /// What `listed` lists, listed in the rail's own roster (the session's,
    /// which leaving the network empties), and the rows read again: a
    /// test's stand-in for the node's read.
    #[cfg(any(test, feature = "test-support"))]
    pub fn read_off(&mut self, listed: Roster, cx: &mut Context<Self>) {
        self.roster.relist_from(&listed);
        self.refresh(cx);
    }

    /// `program`'s unread count (`host.badge`); 0 or less takes it off.
    /// Notifies only when it moved.
    pub fn set_badge(&mut self, program: &'static str, count: i64, cx: &mut Context<Self>) {
        let was = match count > 0 {
            true => self.badges.insert(program, count),
            false => self.badges.remove(program),
        };
        if was != (count > 0).then_some(count) {
            cx.notify();
        }
    }

    fn set_badges(&mut self, badges: BTreeMap<&'static str, i64>, cx: &mut Context<Self>) -> bool {
        if badges == self.badges {
            return false;
        }
        self.badges = badges;
        cx.notify();
        true
    }
}

/// The link a link path (`@owner/name/...`) names on `chain`.
fn link_of(chain: &str, path: &str) -> Option<String> {
    let mut segments = path.split('/');
    let first = segments.next()?;
    let program = match first.strip_prefix('@') {
        Some(owner) => format!("{owner}/{}", segments.next()?),
        None => first.to_owned(),
    };
    ducklink::mint(chain, &program, &segments.collect::<Vec<_>>())
}

/// Where a link goes ([`Rail::opening`]).
#[derive(Debug, PartialEq)]
pub enum Opening {
    /// `program`'s seat comes forward and its view is handed `route`;
    /// `notice` says what of the link it does not show.
    Seat {
        program: &'static str,
        route: Option<String>,
        notice: Option<Phrase>,
    },
    /// A chain link to `program` on another chain, `chain`: not
    /// this chain's page to show, read before anything this network lists.
    /// Each shell goes to a node it knows on that chain, else says whose
    /// link it is.
    Elsewhere {
        program: String,
        chain: ducklink::ChainId,
    },
    /// The link is access info: the network it names is added.
    Invite,
    /// An address for the system browser.
    Browser(String),
    /// Nothing opens; the notice says why.
    Nothing(Phrase),
    /// A link asked before what picks its view, or this network's chain, is read.
    Waiting,
}

/// What the rail has read of the network in hand that a link's opening depends on.
#[derive(Clone, Copy)]
struct Read {
    network_in_hand: bool,
    rows: bool,
    manifests: bool,
    a_node_listed_them: bool,
}

/// Whether a program says which blobs hold what its links name, so what opens a file picks the view.
type GivesContents<'r> = &'r dyn Fn(&str) -> bool;

/// What a link under one program names of another: a view that takes that kind of resource opens it.
fn resource_of(link: &ducklink::Link) -> Option<ResourcePath> {
    let tail: Vec<&str> = link.tail.iter().map(String::as_str).collect();
    ResourcePath::read(&tail)
}

fn elsewhere(parsed: &Link, here: &str) -> Option<Opening> {
    let Link::Chain(link) = parsed else {
        return None;
    };
    (link.chain.to_string() != here).then(|| Opening::Elsewhere {
        program: link.program.clone(),
        chain: link.chain.clone(),
    })
}

fn waits_for_views(
    parsed: &Link,
    read: Read,
    lists: impl Fn(&str) -> bool,
    gives_contents: GivesContents<'_>,
) -> bool {
    if !read.network_in_hand {
        return false;
    }
    match parsed {
        _ if !read.rows => true,
        Link::Chain(link) => {
            let a_manifest_picks_its_view =
                resource_of(link).is_some() || gives_contents(&link.program);
            let may_yet_be_listed = !read.a_node_listed_them && !lists(&link.program);
            may_yet_be_listed || (a_manifest_picks_its_view && !read.manifests)
        }
        Link::View { .. } | Link::Web(_) | Link::Unknown => false,
    }
}

fn taken(parsed: &Link, taker: impl Fn(&str) -> Option<(&'static str, u32)>) -> Option<Opening> {
    let Link::Chain(link) = parsed else {
        return None;
    };
    let named = resource_of(link)?;
    let (program, level) = taker(&manifest::taken_type(&named.program, &named.kind))?;
    let kind = named.kind;
    let taken = manifest::Taken {
        id: named.id,
        anchor: named.parts,
        seq: named.number,
    };
    let route = taken.route_for(&kind, level);
    let routed = manifest::Taken::of_taken(&route, &kind).is_some_and(|read| read == taken);
    (routed && crate::runtime::valid_route(&route)).then_some(Opening::Seat {
        program,
        route: Some(route),
        notice: None,
    })
}

fn unknown_link() -> Phrase {
    phrase(
        "This link is not one this app opens.",
        "이 앱이 여는 링크가 아닙니다.",
    )
}

fn opening(
    parsed: Link,
    lists: impl Fn(&str) -> bool,
    opener: impl Fn(&str) -> Option<&'static str>,
    gives_contents: GivesContents<'_>,
) -> Opening {
    let seat = |program, route, notice| Opening::Seat {
        program,
        route,
        notice,
    };
    let file = match &parsed {
        Link::Chain(link) if gives_contents(&link.program) => Some(link.tail.join("/")),
        _ => None,
    };
    let path = file
        .filter(|file| crate::runtime::valid_route(file))
        .map(|file| format!("/{file}"));
    let opened = path.and_then(|path| Some((opener(&path)?, path)));
    if let Some((program, path)) = opened {
        return seat(program, Some(path), None);
    }
    match parsed {
        Link::View { program, route } => seat(program, route, None),
        Link::Chain(parsed) if !lists(&parsed.program) => Opening::Nothing(phrase(
            format!("No view here opens {} links.", parsed.program),
            format!("{} 링크를 여는 화면이 없습니다.", parsed.program),
        )),
        Link::Chain(parsed) => {
            let program = crate::runtime::intern(&parsed.program);
            let route = parsed.tail.join("/");
            let opens_there = route.is_empty() || crate::runtime::valid_route(&route);
            if opens_there {
                seat(program, (!route.is_empty()).then_some(route), None)
            } else {
                let said = phrase(
                    format!("{program} can't open that part of the link."),
                    format!("{program}에서 링크의 그 부분을 열 수 없습니다."),
                );
                seat(program, None, Some(said))
            }
        }
        Link::Web(url) => Opening::Browser(url),
        Link::Unknown => Opening::Nothing(unknown_link()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_that_was_not_read_says_what_brings_it_back_and_never_promises_a_refusal_away() {
        use crate::session::Link;
        let said = |list: ProgramList, link: &Link| {
            let (why, next) = list.why("testpond", link, Tongue::English)?;
            Some(format!("{why}. {next}"))
        };
        let away = "Can't connect to testpond right now. It opens by itself once it connects.";
        for link in [Link::Connected, Link::Reconnecting, Link::Offline] {
            assert_eq!(said(ProgramList::Unreached, &link).as_deref(), Some(away));
            let unread = said(ProgramList::Unread, &link).unwrap();
            assert!(unread.contains("read again by itself"), "{unread}");
        }
        let refused = Link::Disconnected(Phrase::as_is("node answered 403: forbidden"));
        for list in [
            ProgramList::Unreached,
            ProgramList::Mismatched,
            ProgramList::Unread,
        ] {
            assert_eq!(
                said(list, &refused).as_deref(),
                Some("Can't connect to testpond right now. Its node refused the connection."),
            );
        }
        for said_by_the_mark_or_the_programs in [
            ProgramList::Coming,
            ProgramList::AskedAgain,
            ProgramList::Read,
        ] {
            assert_eq!(said(said_by_the_mark_or_the_programs, &refused), None);
        }
    }
    use gpui_kit::{AppContext as _, TestAppContext};

    const FILES: &str = "ducktape-industries/files";

    fn view(program: &'static str, door: Door) -> RailRow {
        RailRow {
            program,
            label: program.to_owned(),
            icon: String::new(),
            tint: Default::default(),
            group: None,
            description: String::new(),
            places: Vec::new(),
            note: None,
            ships: Ships::View,
            prep: crate::runtime::Prep::Settled,
            door,
        }
    }

    #[test]
    fn a_networks_own_row_opens_its_settings_and_this_computer_opens_halos_view() {
        let roles = abi::Roles::from_iter([
            (abi::role::VALIDATORS, "valset"),
            (abi::role::HALO, "halo"),
            ("profile", "logos"),
        ]);
        let rows = [
            view("valset", Door::LinksOnly),
            view("halo", Door::Rail),
            view("logos", Door::LinksOnly),
        ];
        let settings = |route| {
            let program = "valset";
            Some(NetworkPage::Settings { program, route })
        };
        assert_eq!(network_page(&rows, &roles, |_| false), settings(None));
        assert_eq!(computers_page(&rows, &roles), Some("halo"));

        let listed = [
            view("valset", Door::Rail),
            view("halo", Door::Rail),
            view("logos", Door::LinksOnly),
        ];
        let names_settings = |program: &str| program == "valset";
        assert_eq!(
            network_page(&listed, &roles, names_settings),
            settings(Some("settings")),
            "a view with a door of its own opens at the place it names"
        );
    }

    #[test]
    fn this_computers_page_is_there_only_where_the_view_of_computers_names_it() {
        let roles = |halo: Option<&'static str>| {
            let validators = Some((abi::role::VALIDATORS, "valset"));
            let halo = halo.map(|program| (abi::role::HALO, program));
            abi::Roles::from_iter(validators.into_iter().chain(halo))
        };
        let ships = |ships| {
            let halo = RailRow {
                ships,
                ..view("halo", Door::Rail)
            };
            [view("valset", Door::Rail), halo]
        };
        let rows = ships(Ships::View);
        let page = |halo, names: fn(&str) -> Option<bool>| own_computer(&rows, &roles(halo), names);
        let named = OwnComputer::At(OwnComputerPage {
            program: "halo",
            route: "this-computer",
        });
        assert_eq!(page(Some("halo"), |program| Some(program == "halo")), named);
        assert_eq!(page(Some("halo"), |_| Some(false)), OwnComputer::Nowhere);
        assert_eq!(page(Some("halo"), |_| None), OwnComputer::Unread);
        assert_eq!(
            page(None, |_| Some(true)),
            OwnComputer::Nowhere,
            "the validators' view switches nothing"
        );
        let without = |ships: [RailRow; 2]| own_computer(&ships, &roles(Some("halo")), |_| None);
        assert_eq!(without(ships(Ships::Nothing)), OwnComputer::Nowhere);
        assert_eq!(
            without(ships(Ships::Unknown)),
            OwnComputer::Unread,
            "nobody is told there is none before its code is read"
        );
    }

    #[test]
    fn an_older_networks_own_row_opens_its_logo_and_this_computer_the_validators_view() {
        let roles = abi::Roles::from_iter([
            (abi::role::VALIDATORS, "valset"),
            (abi::role::HALO, "halo"),
            ("profile", "logos"),
        ]);
        let halo = RailRow {
            ships: Ships::Nothing,
            ..view("halo", Door::Rail)
        };
        let rows = [
            view("valset", Door::Rail),
            halo,
            view("logos", Door::LinksOnly),
        ];
        assert_eq!(
            network_page(&rows, &roles, |_| false),
            Some(NetworkPage::Logo("logos"))
        );
        assert_eq!(computers_page(&rows, &roles), Some("valset"));
        assert_eq!(network_page(&rows[..2], &roles, |_| false), None);
    }

    const CONVERSATIONS: &str = "ducktape-industries/conversations";

    fn gives_contents(program: &str) -> bool {
        program == FILES
    }

    fn conversation(chain: &str, path: &str) -> String {
        let path: Vec<&str> = path.split('/').collect();
        ducklink::mint(chain, CONVERSATIONS, &path).unwrap()
    }

    #[test]
    fn a_conversation_link_opens_in_the_view_that_takes_its_resource_type() {
        let here = "testkit#0a1b2c3d";
        let link =
            |path: &str| Link::Chain(ducklink::Link::parse(&conversation(here, path)).unwrap());
        let older = view_wire::MARKED_TAKEN_LEVEL - 1;
        let chat =
            |level: u32| move |taken: &str| (taken == "chat/room").then_some(("chat", level));
        let seat = |route: &str| {
            Some(Opening::Seat {
                program: "chat",
                route: Some(route.into()),
                notice: None,
            })
        };
        let in_thread = "chat/room/channel-1/thread:7/9";
        assert_eq!(
            taken(&link(in_thread), chat(older)),
            seat("channel-1/thread:7/9")
        );
        assert_eq!(
            taken(&link("chat/room/channel-1/9"), chat(older)),
            seat("channel-1/9")
        );
        assert_eq!(
            taken(&link("chat/room/channel-1"), chat(older)),
            seat("channel-1")
        );
        let marking = view_wire::MARKED_TAKEN_LEVEL;
        assert_eq!(
            taken(&link(in_thread), chat(marking)),
            seat("room:channel-1/thread:7/9")
        );
        assert_eq!(
            taken(&link("chat/room/channel-1"), chat(marking)),
            seat("room:channel-1")
        );
        let nobody = |_: &str| None;
        assert_eq!(taken(&link("chat/room/channel-1/9"), nobody), None);
        let chat_link = ducklink::mint(here, "chat", &["room", "channel-1"]).unwrap();
        let chat_link = Link::Chain(ducklink::Link::parse(&chat_link).unwrap());
        assert_eq!(taken(&chat_link, chat(older)), None);
        for own in [
            &["programs", "change", "3134"][..],
            &["programs", "blob", "main", "src", "lib.rs"],
            &["home", "tech", "notes", "12"],
        ] {
            let link = ducklink::mint(here, "chat", own).unwrap();
            let link = Link::Chain(ducklink::Link::parse(&link).unwrap());
            assert_eq!(
                taken(&link, chat(older)),
                None,
                "{own:?} is its own program's"
            );
        }
    }

    #[gpui_kit::test]
    fn a_person_lands_in_the_view_that_takes_a_conversation_and_a_frame_draws_it_in_its_own(
        cx: &mut TestAppContext,
    ) {
        const TAKER: &str = "framing-test-task";
        let here = "framing-test#0a1b2c3d";
        let roster = Roster::listing(&[TAKER, CONVERSATIONS]);
        let (_send, changes) = futures::channel::mpsc::unbounded();
        let session = cx.update(crate::session::tests::session);
        let network = crate::runtime::Network::new();
        let rail = cx.new(|cx| Rail::new(network, roster, changes, &session, cx));
        let task = vec!["ducktape-industries/task/task".to_owned()];
        crate::runtime::opens::takes(here, TAKER, task, view_wire::MARKED_TAKEN_LEVEL);
        let link = conversation(here, "@ducktape-industries/task/task/1169/5");
        let (lands, framed) = rail.read_with(cx, |rail, app| {
            (rail.opening(&link, here, app), rail.framing(&link, here))
        });
        crate::runtime::opens::takes(here, TAKER, Vec::new(), 0);
        assert_eq!(
            lands,
            Opening::Seat {
                program: TAKER,
                route: Some("task:1169/5".into()),
                notice: None,
            }
        );
        assert!(
            matches!(framed, Opening::Seat { program, .. } if program == CONVERSATIONS),
            "{framed:?}"
        );
    }

    #[gpui_kit::test]
    fn a_conversation_lands_in_the_view_that_takes_it_under_each_name_its_program_goes_by(
        cx: &mut TestAppContext,
    ) {
        const TAKER: &str = "renamed-chat-test-view";
        const WRITTEN: &str = "ducktape-industries/chat";
        let here = "renamed-chat-test#0a1b2c3d";
        let renamed = Roster::listing(&[TAKER, WRITTEN, CONVERSATIONS]);
        renamed.renamed(vec![("chat".to_owned(), WRITTEN.to_owned())]);
        let put_up = Roster::listing(&[TAKER, CONVERSATIONS]);
        put_up.list_for_test(crate::backend::views::Program {
            name: "chat".into(),
            code: abi::BlobId::Sha256([7; 32]),
            bare: false,
        });
        put_up.written_for_test("chat", WRITTEN);
        let lands = Opening::Seat {
            program: TAKER,
            route: Some("room:general/5".into()),
            notice: None,
        };
        for (roster, takes) in [
            (renamed, "chat/room"),
            (put_up, "ducktape-industries/chat/room"),
        ] {
            let (_send, changes) = futures::channel::mpsc::unbounded();
            let session = cx.update(crate::session::tests::session);
            let network = crate::runtime::Network::new();
            let rail = cx.new(|cx| Rail::new(network, roster, changes, &session, cx));
            let room = vec![takes.to_owned()];
            crate::runtime::opens::takes(here, TAKER, room, view_wire::MARKED_TAKEN_LEVEL);
            for program in ["chat", "@ducktape-industries/chat"] {
                let link = conversation(here, &format!("{program}/room/general/5"));
                let opened = rail.read_with(cx, |rail, app| rail.opening(&link, here, app));
                assert_eq!(opened, lands, "{link} where {takes} is taken");
            }
            crate::runtime::opens::takes(here, TAKER, Vec::new(), 0);
        }
    }

    #[gpui_kit::test]
    fn a_conversation_asked_before_the_views_are_read_waits_rather_than_opening_alone(
        cx: &mut TestAppContext,
    ) {
        let here = "waiting-test#0a1b2c3d";
        let roster = Roster::listing(&["chat", CONVERSATIONS]);
        let (_send, changes) = futures::channel::mpsc::unbounded();
        let session = cx.update(crate::session::tests::session);
        session.update(cx, |session, cx| {
            let state = crate::session::SessionState {
                chain: here.to_owned(),
                ..Default::default()
            };
            session.seed(state, cx)
        });
        let network = crate::runtime::Network::new();
        let rail = cx.new(|cx| Rail::new(network, roster, changes, &session, cx));
        let link = conversation(here, "chat/room/channel-1/5");
        let opened = rail.read_with(cx, |rail, app| rail.opening(&link, here, app));
        assert_eq!(opened, Opening::Waiting);
    }

    #[gpui_kit::test]
    fn a_link_to_a_program_added_since_this_device_kept_the_list_opens_once_the_list_is_read(
        cx: &mut TestAppContext,
    ) {
        let here = "added-since-test#0a1b2c3d";
        let (_send, changes) = futures::channel::mpsc::unbounded();
        let session = cx.update(crate::session::tests::session);
        session.update(cx, |session, cx| {
            let state = crate::session::SessionState {
                chain: here.to_owned(),
                ..Default::default()
            };
            session.seed(state, cx)
        });
        let network = crate::runtime::Network::new();
        let kept = Roster::kept_listing(&["chat"]);
        let rail = cx.new(|cx| Rail::new(network, kept, changes, &session, cx));
        let opened = |program: &str, cx: &mut TestAppContext| {
            let link = ducklink::mint(here, program, &["a"]).unwrap();
            rail.read_with(cx, |rail, app| rail.opening(&link, here, app))
        };
        let seat = |program| Opening::Seat {
            program,
            route: Some("a".into()),
            notice: None,
        };
        assert_eq!(opened("chat", cx), seat("chat"));
        assert_eq!(opened("added-since", cx), Opening::Waiting);
        let read = Roster::listing(&["chat", "added-since"]);
        rail.update(cx, |rail, cx| rail.read_off(read, cx));
        assert_eq!(opened("added-since", cx), seat("added-since"));
        let without_it = Roster::listing(&["chat"]);
        rail.update(cx, |rail, cx| rail.read_off(without_it, cx));
        assert!(matches!(opened("added-since", cx), Opening::Nothing(_)));
    }

    #[test]
    fn a_link_waits_only_for_what_picks_its_view() {
        let here = "testkit#0a1b2c3d";
        let to = |chain: &str, program: &str| {
            let minted = ducklink::mint(chain, program, &["a"]).unwrap();
            Link::Chain(ducklink::Link::parse(&minted).unwrap())
        };
        let unread = Read {
            network_in_hand: true,
            rows: false,
            manifests: false,
            a_node_listed_them: false,
        };
        let rows_only = Read {
            network_in_hand: true,
            rows: true,
            manifests: false,
            a_node_listed_them: true,
        };
        let all = Read {
            network_in_hand: true,
            rows: true,
            manifests: true,
            a_node_listed_them: true,
        };
        let none_in_hand = Read {
            network_in_hand: false,
            rows: false,
            manifests: false,
            a_node_listed_them: false,
        };
        let kept = Read {
            a_node_listed_them: false,
            ..all
        };
        let lists = |program: &str| program != "added-since";
        let waits =
            |parsed: &Link, read: Read| waits_for_views(parsed, read, lists, &gives_contents);
        let conversation = conversation(here, "chat/room/general/5");
        let conversation = Link::Chain(ducklink::Link::parse(&conversation).unwrap());
        assert!(waits(&conversation, unread));
        assert!(waits(&conversation, rows_only));
        assert!(!waits(&conversation, all));
        assert!(waits(&to(here, FILES), rows_only));
        assert!(waits(&to(here, "chat"), unread));
        assert!(!waits(&to(here, "chat"), rows_only));
        assert!(!waits(&to(here, "chat"), kept));
        assert!(waits(&to(here, "added-since"), kept));
        assert!(!waits(&to(here, "added-since"), all));
        let renamed = |program: &str| program == "renamed-files";
        let renamed_files = to(here, "renamed-files");
        assert!(waits_for_views(&renamed_files, rows_only, lists, &renamed));
        assert!(!waits(&renamed_files, rows_only));
        let web = Link::Web("https://ducktape.dev".into());
        assert!(waits(&web, unread));
        assert!(!waits(&web, rows_only));
        assert!(waits(&Link::Unknown, unread));
        assert!(!waits(&Link::Unknown, rows_only));
        assert!(!waits(&conversation, none_in_hand));
        assert!(!waits(&Link::Unknown, none_in_hand));
    }

    #[test]
    fn a_link_opens_its_program_on_this_chain_only() {
        let lists = |program: &str| program == "chat";
        let link = |chain: &str, program: &str, tail: &[&str]| {
            let minted = ducklink::mint(chain, program, tail).unwrap();
            ducklink::Link::parse(&minted).unwrap()
        };
        let here = "testkit#0a1b2c3d";
        let opening =
            |parsed, lists| super::opening(parsed, lists, |_: &str| None, &gives_contents);
        assert_eq!(
            opening(Link::Chain(link(here, "chat", &["room", "42"])), lists),
            Opening::Seat {
                program: "chat",
                route: Some("room/42".into()),
                notice: None
            }
        );
        let away = Link::Chain(link("elsewhere#0a1b2c3d", "chat", &["room"]));
        assert_eq!(
            super::elsewhere(&away, here),
            Some(Opening::Elsewhere {
                program: "chat".into(),
                chain: "elsewhere#0a1b2c3d".parse().unwrap()
            })
        );
        let home = Link::Chain(link(here, "chat", &["room"]));
        assert_eq!(super::elsewhere(&home, here), None);
        assert_eq!(
            opening(Link::Chain(link(here, "forge", &[])), lists),
            Opening::Nothing(phrase(
                "No view here opens forge links.",
                "forge 링크를 여는 화면이 없습니다."
            ))
        );
        assert_eq!(
            opening(Link::Unknown, lists),
            Opening::Nothing(unknown_link())
        );
        assert_eq!(
            opening(Link::Web("https://ducktape.dev".into()), lists),
            Opening::Browser("https://ducktape.dev".into())
        );
    }

    #[gpui_kit::test]
    fn a_link_to_another_network_is_elsewhere_whatever_this_one_lists(cx: &mut TestAppContext) {
        let (here, there) = ("elsewhere-test#0a1b2c3d", "elsewhere#0a1b2c3d");
        let reading = |chain: &str, listed: Roster, cx: &mut TestAppContext| {
            let (_send, changes) = futures::channel::mpsc::unbounded();
            let session = cx.update(crate::session::tests::session);
            session.update(cx, |session, cx| {
                let state = crate::session::SessionState {
                    chain: chain.to_owned(),
                    ..Default::default()
                };
                session.seed(state, cx)
            });
            let network = crate::runtime::Network::new();
            cx.new(|cx| Rail::new(network, listed, changes, &session, cx))
        };
        for program in ["chat", "only-there", FILES] {
            let link = ducklink::mint(there, program, &["a"]).unwrap();
            for listed in [&[][..], &["chat"][..]] {
                let rail = reading(here, Roster::listing(listed), cx);
                let opened = rail.read_with(cx, |rail, app| rail.opening(&link, here, app));
                let elsewhere = matches!(
                    &opened,
                    Opening::Elsewhere { chain, .. } if chain.to_string() == there
                );
                assert!(elsewhere, "{program} with {listed:?} listed: {opened:?}");
            }
        }
    }

    #[test]
    fn a_files_link_opens_in_the_view_that_opens_its_extension() {
        let here = "testkit#0a1b2c3d";
        let lists = |program: &str| program == FILES;
        let opener = |path: &str| path.ends_with(".grida").then_some("canvas");
        let opening =
            |parsed, lists, opener| super::opening(parsed, lists, opener, &gives_contents);
        let files = |chain: &str, tail: &[&str]| {
            let minted = ducklink::mint(chain, FILES, tail).unwrap();
            Link::Chain(ducklink::Link::parse(&minted).unwrap())
        };
        assert_eq!(
            opening(
                files(here, &["shared", "grida", "plan.grida"]),
                lists,
                opener
            ),
            Opening::Seat {
                program: "canvas",
                route: Some("/shared/grida/plan.grida".into()),
                notice: None
            }
        );
        assert_eq!(
            opening(files(here, &["shared", "notes.md"]), lists, opener),
            Opening::Seat {
                program: FILES,
                route: Some("shared/notes.md".into()),
                notice: None
            }
        );
    }

    #[gpui_kit::test]
    fn a_files_link_of_either_name_opens_and_frames_in_its_extension_view_once_files_is_renamed(
        cx: &mut TestAppContext,
    ) {
        const CANVAS: &str = "renamed-files-canvas";
        const RENAMED: &str = "ducktape-industries/files";
        let here = "renamed-files-test#0a1b2c3d";
        let roster = Roster::listing(&[CANVAS]);
        roster.declares_for_test(
            RENAMED,
            &crate::runtime::artifact::contents_declared_for_test(),
        );
        roster.renamed(vec![("files".to_owned(), RENAMED.to_owned())]);
        let network = crate::runtime::Network::new();
        network.bind_for_test(here);
        let (_send, changes) = futures::channel::mpsc::unbounded();
        let session = cx.update(crate::session::tests::session);
        let rail = cx.new(|cx| Rail::new(network, roster, changes, &session, cx));
        crate::runtime::opens::seen(here, CANVAS, vec!["grida".into()]);
        let tail = ["shared", "design", "box.grida", "desktop-light"];
        let canvas = Opening::Seat {
            program: CANVAS,
            route: Some("/shared/design/box.grida/desktop-light".into()),
            notice: None,
        };
        for program in ["files", RENAMED] {
            let link = ducklink::mint(here, program, &tail).unwrap();
            let (opened, framed) = rail.read_with(cx, |rail, app| {
                (rail.opening(&link, here, app), rail.framing(&link, here))
            });
            assert_eq!(opened, canvas, "{link}");
            assert_eq!(framed, canvas, "{link}");
        }
        crate::runtime::opens::seen(here, CANVAS, Vec::new());
    }

    #[test]
    fn a_web_link_goes_to_the_system_browser_even_where_a_view_named_browser_is_listed() {
        let lists = |program: &str| program == "browser";
        let sign_in = "https://example.com/sign-in";
        assert_eq!(
            super::opening(
                Link::Web(sign_in.into()),
                lists,
                |_: &str| None,
                &gives_contents
            ),
            Opening::Browser(sign_in.into())
        );
    }

    #[test]
    fn a_view_naming_an_icon_the_app_does_not_bundle_is_listed_with_none() {
        let network = crate::runtime::Network::new();
        let icons = [
            ("rail-bundled", "icons/circle-check.svg"),
            ("rail-unbundled", "icons/check-circle.svg"),
            ("rail-iconless", ""),
        ];
        for (program, icon) in icons {
            crate::runtime::seat_compiled_for_test(&network, program, program, icon);
        }
        let roster = Roster::listing(&icons.map(|(program, _)| program));
        let listed = super::rows(&network, &roster, &gpui_kit::assets::AllAssets);
        let icons: Vec<&str> = listed.iter().map(|row| row.icon.as_str()).collect();
        assert_eq!(icons, ["icons/circle-check.svg", "", ""]);
    }

    #[gpui_kit::test]
    fn a_roster_change_recomputes_the_rail_once_and_notifies_only_on_change(
        cx: &mut TestAppContext,
    ) {
        const PROGRAM: &str = "rail-drain-view";
        let roster = Roster::listing(&[PROGRAM]);
        let network = crate::runtime::Network::new();
        let (send, changes) = futures::channel::mpsc::unbounded();
        let session = cx.update(crate::session::tests::session);
        let rail = cx.new(|cx| Rail::new(network.clone(), roster.clone(), changes, &session, cx));
        let (seen, _observing) = crate::session::tests::notifies(&rail, cx);
        let note = |cx: &mut TestAppContext| rail.read_with(cx, |rail, _| rail.rows()[0].note);
        assert_eq!(note(cx), Some(crate::runtime::Note::Loading));

        crate::runtime::seat_for_test(&network, PROGRAM, 400);
        send.unbounded_send(()).unwrap();
        cx.run_until_parked();
        assert_eq!(seen.get(), 1, "the rail moved and said nothing");
        assert_eq!(note(cx), None, "the rail still says the view loads");
        assert!(rail.read_with(cx, |rail, _| rail.rows() == network.rail(&roster)));

        send.unbounded_send(()).unwrap();
        send.unbounded_send(()).unwrap();
        cx.run_until_parked();
        assert_eq!(seen.get(), 1, "rows that did not move notified");
    }
}
