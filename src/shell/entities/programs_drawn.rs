//! The programs a window offers to open, derived at the top: the rail's rows and badges, and the
//! ink they are drawn in. The empty desk and an empty window draw them.
use super::{Prefs, Rail, Slice};
use crate::runtime::RailRow;
use ducktape_host::session::{Derived, Reads};
use gpui_kit::{App, AppContext as _, Entity};
use std::collections::BTreeMap;

/// What a window's empty panes draw.
#[derive(Clone, PartialEq)]
pub(crate) struct ProgramsDrawn {
    pub(crate) dark: bool,
    pub(crate) rows: Vec<RailRow>,
    pub(crate) badges: BTreeMap<&'static str, i64>,
}

/// The entities a window's programs are derived from.
#[derive(Clone)]
pub(crate) struct ProgramsSources {
    pub(crate) rail: Entity<Rail>,
    pub(crate) prefs: Entity<Slice<Prefs>>,
}

impl ProgramsSources {
    fn drawn(&self, reads: &Reads) -> ProgramsDrawn {
        let rail = reads.read(&self.rail);
        ProgramsDrawn {
            dark: reads.read(&self.prefs).get().dark(),
            rows: rail.rows().to_vec(),
            badges: rail.badges().clone(),
        }
    }

    pub(crate) fn derive(self, cx: &mut App) -> Entity<Derived<ProgramsDrawn>> {
        cx.new(|cx| {
            let read = self.clone();
            Derived::new(move |reads| read.drawn(reads), cx)
        })
    }
}
