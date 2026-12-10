//! The programs the bar lists, each by the name its view gives itself, and
//! each view's unread count. The rows are read off the roster once per
//! change a loader thread, a seat coming or going, or a retry reports on the
//! roster's channel, never at a draw, and at once as the network is left
//! (the session empties the roster then); the badges come from each view's
//! `Intent::Badge` (`Seats`), and go when the network is left.
use super::{Session, SessionEvent};
use crate::backend::WebLinks;
use crate::runtime::{Link, Network, Prep, RailRow, Roster};
use futures::StreamExt as _;
use futures::channel::mpsc::UnboundedReceiver;
use gpui_kit::{Context, Entity, Subscription, Task};
use std::collections::BTreeMap;
use std::sync::Arc;
use view_wire::manifest;

pub struct Rail {
    rows: Vec<RailRow>,
    badges: BTreeMap<&'static str, i64>,
    roster: Roster,
    network: Arc<Network>,
    _drain: Task<()>,
    _session: Subscription,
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
        Self {
            rows: network.rail(&roster),
            badges: BTreeMap::new(),
            roster,
            network,
            _drain: drain,
            _session: leaving,
        }
    }

    /// A link read against the programs the node lists (`Roster::parse_link`).
    pub fn parse_link(&self, link: &str) -> Link {
        self.network.parse_link(&self.roster, link)
    }

    /// Where `link` goes, read against the programs the node lists,
    /// `chain`, the chain in hand, and `web_links`, where this device opens
    /// a web link. Each shell opens it its own way (the desktop's desk, the
    /// phone's stack).
    pub fn opening(&self, link: &str, chain: &str, web_links: WebLinks) -> Opening {
        let lists = |program: &str| self.lists(program);
        let parsed = self.parse_link(link);
        let taker = |taken: &str| crate::runtime::opens::taker(chain, taken, lists);
        if let Some(taken) = taken(&parsed, taker, chain) {
            return taken;
        }
        let opener = |path: &str| crate::runtime::opens::view_for(path, lists);
        let browse_view = crate::render::web::view_for;
        opening(parsed, lists, opener, browse_view, web_links, chain)
    }

    /// Whether the node lists `program`.
    pub fn lists(&self, program: &str) -> bool {
        self.roster.lists(program)
    }

    pub fn decides(&self, link: &str, web_links: WebLinks) -> bool {
        let Link::Web(url) = self.parse_link(link) else {
            return true;
        };
        match web_links {
            WebLinks::SystemBrowser => true,
            WebLinks::Ducktape => {
                crate::render::web::view_for(&url).is_some_and(|view| self.lists(view))
                    || self.rows.iter().all(|row| row.prep == Prep::Settled)
            }
        }
    }

    pub fn rows(&self) -> &[RailRow] {
        &self.rows
    }

    /// Each view's unread count.
    pub fn badges(&self) -> &BTreeMap<&'static str, i64> {
        &self.badges
    }

    /// `program`'s unread count; 0 with none.
    pub fn badge(&self, program: &str) -> i64 {
        self.badges.get(program).copied().unwrap_or(0)
    }

    /// The rows read off the roster again; notifies only when they moved.
    pub fn refresh(&mut self, cx: &mut Context<Self>) -> bool {
        let rows = self.network.rail(&self.roster);
        if rows == self.rows {
            return false;
        }
        self.rows = rows;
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

/// Where a link goes ([`Rail::opening`]).
#[derive(Debug, PartialEq)]
pub enum Opening {
    /// `program`'s seat comes forward and its view is handed `route`;
    /// `notice` says what of the link it does not show.
    Seat {
        program: &'static str,
        route: Option<String>,
        notice: Option<String>,
    },
    /// A chain link to `program` on another chain, `chain`: not
    /// this chain's page to show. The desktop opens `program` and says so;
    /// the phone, as the Expo app, says whose link it is and opens nothing.
    Elsewhere {
        program: &'static str,
        chain: ducklink::ChainId,
    },
    /// An address for the system browser.
    Browser(String),
    /// Nothing opens; the notice says why.
    Nothing(String),
}

fn taken(
    parsed: &Link,
    taker: impl Fn(&str) -> Option<&'static str>,
    chain: &str,
) -> Option<Opening> {
    let Link::Chain(link) = parsed else {
        return None;
    };
    if link.program != conversations::PROGRAM || link.chain.to_string() != chain {
        return None;
    }
    let tail: Vec<&str> = link.tail.iter().map(String::as_str).collect();
    let (at, seq) = conversations::link::of(&tail)?;
    let program = taker(&manifest::taken_type(
        &at.resource.program,
        &at.resource.kind,
    ))?;
    let taken = manifest::Taken {
        id: at.resource.id,
        anchor: (at.anchor.into_iter())
            .map(|part| (part.kind, part.id))
            .collect(),
        seq,
    };
    let route = taken.route();
    let routed = manifest::Taken::of_route(&route).is_some_and(|read| read == taken);
    (routed && crate::runtime::valid_route(&route)).then_some(Opening::Seat {
        program,
        route: Some(route),
        notice: None,
    })
}

fn opening(
    parsed: Link,
    lists: impl Fn(&str) -> bool,
    opener: impl Fn(&str) -> Option<&'static str>,
    browse_view: impl Fn(&str) -> Option<&'static str>,
    web_links: WebLinks,
    chain: &str,
) -> Opening {
    let seat = |program, route, notice| Opening::Seat {
        program,
        route,
        notice,
    };
    if let Link::Chain(file) = &parsed
        && file.program == "files"
        && file.chain.to_string() == chain
        && crate::runtime::valid_route(&file.tail.join("/"))
    {
        let path = format!("/{}", file.tail.join("/"));
        if let Some(program) = opener(&path) {
            return seat(program, Some(path), None);
        }
    }
    match parsed {
        Link::View { program, route } => seat(program, route, None),
        Link::Chain(parsed) if !lists(&parsed.program) => {
            Opening::Nothing(format!("No view here opens {} links.", parsed.program))
        }
        Link::Chain(parsed) => {
            let program = crate::runtime::intern(&parsed.program);
            let route = parsed.tail.join("/");
            if parsed.chain.to_string() != chain {
                Opening::Elsewhere {
                    program,
                    chain: parsed.chain,
                }
            } else if route.is_empty() || crate::runtime::valid_route(&route) {
                seat(program, (!route.is_empty()).then_some(route), None)
            } else {
                let said = format!("{program} can't open that part of the link.");
                seat(program, None, Some(said))
            }
        }
        Link::Web(url) => {
            let tab = match web_links {
                WebLinks::Ducktape => browse_view(&url).filter(|view| lists(view)),
                WebLinks::SystemBrowser => None,
            };
            match tab {
                Some(program) => seat(program, Some(url), None),
                None => Opening::Browser(url),
            }
        }
        Link::Unknown => Opening::Nothing("This link is not one this app opens.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{AppContext as _, TestAppContext};

    #[test]
    fn a_conversation_link_opens_in_the_view_that_takes_its_resource_type() {
        let here = "testkit#0a1b2c3d";
        let link = |chain: &str, anchor: Vec<conversations::Part>, seq: Option<u64>| {
            let resource = conversations::Resource::new("chat", "room", "channel-1");
            let path =
                conversations::link::path(&conversations::Address::at(resource, anchor), seq);
            let tail: Vec<&str> = path.iter().map(String::as_str).collect();
            let minted = ducklink::mint(chain, conversations::PROGRAM, &tail).unwrap();
            Link::Chain(ducklink::Link::parse(&minted).unwrap())
        };
        let chat = |taken: &str| (taken == "chat/room").then_some("chat");
        let seat = |route: &str| {
            Some(Opening::Seat {
                program: "chat",
                route: Some(route.into()),
                notice: None,
            })
        };
        let thread = vec![conversations::Part::new("thread", "7")];
        assert_eq!(
            taken(&link(here, thread, Some(9)), chat, here),
            seat("channel-1/thread:7/9")
        );
        assert_eq!(
            taken(&link(here, Vec::new(), Some(9)), chat, here),
            seat("channel-1/9")
        );
        assert_eq!(
            taken(&link(here, Vec::new(), None), chat, here),
            seat("channel-1")
        );
        let nobody = |_: &str| None;
        assert_eq!(taken(&link(here, Vec::new(), Some(9)), nobody, here), None);
        let elsewhere = "testkit#ffffffff";
        assert_eq!(
            taken(&link(elsewhere, Vec::new(), Some(9)), chat, here),
            None
        );
        let chat_link = ducklink::mint(here, "chat", &["room", "channel-1"]).unwrap();
        let chat_link = Link::Chain(ducklink::Link::parse(&chat_link).unwrap());
        assert_eq!(taken(&chat_link, chat, here), None);
    }

    #[test]
    fn a_link_opens_its_program_on_this_chain_only() {
        let lists = |program: &str| program == "chat";
        let link = |chain: &str, program: &str, tail: &[&str]| {
            let minted = ducklink::mint(chain, program, tail).unwrap();
            ducklink::Link::parse(&minted).unwrap()
        };
        let here = "testkit#0a1b2c3d";
        let opening = |parsed, lists, here| {
            super::opening(
                parsed,
                lists,
                |_: &str| None,
                |_: &str| None,
                WebLinks::Ducktape,
                here,
            )
        };
        assert_eq!(
            opening(
                Link::Chain(link(here, "chat", &["room", "42"])),
                lists,
                here
            ),
            Opening::Seat {
                program: "chat",
                route: Some("room/42".into()),
                notice: None
            }
        );
        assert_eq!(
            opening(
                Link::Chain(link("elsewhere#0a1b2c3d", "chat", &["room"])),
                lists,
                here
            ),
            Opening::Elsewhere {
                program: "chat",
                chain: "elsewhere#0a1b2c3d".parse().unwrap()
            }
        );
        assert_eq!(
            opening(Link::Chain(link(here, "forge", &[])), lists, here),
            Opening::Nothing("No view here opens forge links.".into())
        );
        assert_eq!(
            opening(Link::Unknown, lists, here),
            Opening::Nothing("This link is not one this app opens.".into())
        );
        assert_eq!(
            opening(Link::Web("https://ducktape.dev".into()), lists, here),
            Opening::Browser("https://ducktape.dev".into())
        );
    }

    #[test]
    fn a_files_link_opens_in_the_view_that_opens_its_extension() {
        let here = "testkit#0a1b2c3d";
        let lists = |program: &str| program == "files";
        let opener = |path: &str| path.ends_with(".grida").then_some("canvas");
        let opening = |parsed, lists, opener, here| {
            super::opening(
                parsed,
                lists,
                opener,
                |_: &str| None,
                WebLinks::Ducktape,
                here,
            )
        };
        let files = |chain: &str, tail: &[&str]| {
            let minted = ducklink::mint(chain, "files", tail).unwrap();
            Link::Chain(ducklink::Link::parse(&minted).unwrap())
        };
        assert_eq!(
            opening(
                files(here, &["shared", "grida", "plan.grida"]),
                lists,
                opener,
                here
            ),
            Opening::Seat {
                program: "canvas",
                route: Some("/shared/grida/plan.grida".into()),
                notice: None
            }
        );
        assert_eq!(
            opening(files(here, &["shared", "notes.md"]), lists, opener, here),
            Opening::Seat {
                program: "files",
                route: Some("shared/notes.md".into()),
                notice: None
            }
        );
        assert_eq!(
            opening(
                files("elsewhere#0a1b2c3d", &["a.grida"]),
                lists,
                opener,
                here
            ),
            Opening::Elsewhere {
                program: "files",
                chain: "elsewhere#0a1b2c3d".parse().unwrap()
            }
        );
    }

    #[test]
    fn a_web_link_opens_in_the_browse_view_or_the_system_browser_as_this_device_chose() {
        let here = "testkit#0a1b2c3d";
        let lists = |program: &str| program == "browser" || program == "chat";
        let browse_view = |_: &str| Some("browser");
        let sign_in = "https://example.com/sign-in";
        let opening = |parsed, web_links| {
            super::opening(parsed, lists, |_: &str| None, browse_view, web_links, here)
        };
        assert_eq!(
            opening(Link::Web(sign_in.into()), WebLinks::Ducktape),
            Opening::Seat {
                program: "browser",
                route: Some(sign_in.into()),
                notice: None
            }
        );
        assert_eq!(
            opening(Link::Web(sign_in.into()), WebLinks::SystemBrowser),
            Opening::Browser(sign_in.into())
        );
        let room = ducklink::mint(here, "chat", &["room", "42"]).unwrap();
        for web_links in [WebLinks::Ducktape, WebLinks::SystemBrowser] {
            assert_eq!(
                opening(
                    Link::Chain(ducklink::Link::parse(&room).unwrap()),
                    web_links
                ),
                Opening::Seat {
                    program: "chat",
                    route: Some("room/42".into()),
                    notice: None
                },
                "a duck:// link left ducktape under {web_links:?}"
            );
        }
    }

    #[gpui_kit::test]
    fn a_web_link_waits_on_the_rail_only_while_it_may_open_in_a_tab(cx: &mut TestAppContext) {
        const PROGRAM: &str = "rail-decides-view";
        let (_send, changes) = futures::channel::mpsc::unbounded();
        let session = cx.update(crate::session::tests::session);
        let rail = cx.new(|cx| {
            Rail::new(
                crate::runtime::Network::new(),
                Roster::listing(&[PROGRAM]),
                changes,
                &session,
                cx,
            )
        });
        let decides = |web_links, cx: &mut TestAppContext| {
            rail.read_with(cx, |rail, _| {
                rail.decides("https://example.com/sign-in", web_links)
            })
        };
        assert!(
            !decides(WebLinks::Ducktape, cx),
            "a link that may open in a tab did not wait on the rail"
        );
        assert!(
            decides(WebLinks::SystemBrowser, cx),
            "a link for the system browser waited on the rail"
        );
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
        assert_eq!(note(cx), Some("Loading"));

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
