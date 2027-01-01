//! The programs a window offers to open, derived at the top: the rail's rows and badges, why they
//! were not read, and how they are drawn. The empty desk and an empty window draw them.
use super::{Known, Prefs, Rail, Session, Slice};
use crate::runtime::{EmptyTab, ProgramList, RailRow};
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::render::Worn;
use ducktape_host::session::{Derived, Link, Reads};
use gpui_kit::{App, AppContext as _, Entity};
use std::collections::BTreeMap;

/// What a window's empty panes draw.
#[derive(Clone, PartialEq)]
pub(crate) struct ProgramsDrawn {
    pub(crate) dark: bool,
    pub(crate) rows: Vec<RailRow>,
    pub(crate) list: ProgramList,
    pub(crate) tab_is_coming: bool,
    pub(crate) badges: BTreeMap<&'static str, i64>,
    pub(crate) network: String,
    pub(crate) worn: Worn,
    pub(crate) link: Link,
}

impl ProgramsDrawn {
    pub(crate) fn unlisted(&self) -> bool {
        self.rows.is_empty() && self.list != ProgramList::Read
    }

    /// Why none is listed, then what comes next, where the read of them failed.
    pub(crate) fn why(&self, t: Tongue) -> Option<(Words, Words)> {
        self.list.why(&self.network, &self.link, t)
    }
}

/// The entities a window's programs are derived from.
#[derive(Clone)]
pub(crate) struct ProgramsSources {
    pub(crate) rail: Entity<Rail>,
    pub(crate) session: Entity<Session>,
    pub(crate) known: Entity<Known>,
    pub(crate) prefs: Entity<Slice<Prefs>>,
}

impl ProgramsSources {
    fn drawn(&self, reads: &Reads) -> ProgramsDrawn {
        let (rail, session) = (reads.read(&self.rail), reads.read(&self.session).get());
        let prefs = reads.read(&self.prefs).get();
        ProgramsDrawn {
            dark: prefs.dark(),
            rows: rail.rows().to_vec(),
            list: rail.list(),
            tab_is_coming: *rail.empty_tab() == EmptyTab::Coming,
            badges: rail.badges().clone(),
            network: session.network.clone(),
            worn: reads.read(&self.known).get().worn_in(session),
            link: session.link.clone(),
        }
    }

    pub(crate) fn derive(self, cx: &mut App) -> Entity<Derived<ProgramsDrawn>> {
        cx.new(|cx| {
            let read = self.clone();
            Derived::new(move |reads| read.drawn(reads), cx)
        })
    }
}
