//! What one window's status dot draws, derived at the top.
use super::{Prefs, Rail, Session, Slice};
use ducktape_host::session::{Derived, Link, Reads};
use gpui_kit::{App, AppContext as _, Entity};

/// What one window's status dot draws: the node's link, and how it breathes.
#[derive(Clone, PartialEq)]
pub(crate) struct DotDrawn {
    pub(crate) link: Link,
    pub(crate) motion: bool,
    pub(crate) dark: bool,
}

/// The entities a window's status dot is derived from.
#[derive(Clone)]
pub(crate) struct DotSources {
    pub(crate) session: Entity<Session>,
    pub(crate) rail: Entity<Rail>,
    pub(crate) prefs: Entity<Slice<Prefs>>,
}

impl DotSources {
    fn drawn(&self, reads: &Reads) -> DotDrawn {
        let (session, prefs) = (
            reads.read(&self.session).get(),
            reads.read(&self.prefs).get(),
        );
        DotDrawn {
            link: reads.read(&self.rail).link_shown(&session.link),
            motion: prefs.motion,
            dark: prefs.dark(),
        }
    }

    pub(crate) fn derive(self, cx: &mut App) -> Entity<Derived<DotDrawn>> {
        cx.new(|cx| {
            let read = self.clone();
            Derived::new(move |reads| read.drawn(reads), cx)
        })
    }
}
