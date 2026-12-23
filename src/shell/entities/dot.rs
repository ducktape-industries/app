//! Where one window's status dot sits, the node button's empty well as the bar last laid it out
//! (chrome's probe commits it after the frame), and what the dot draws there, derived at the top.
use super::{Prefs, Rail, Session, Slice};
use ducktape_host::session::{Derived, Link, Reads};
use gpui_kit::{App, AppContext as _, Bounds, Entity, Pixels};

pub(crate) type DotSlot = Slice<Option<Bounds<Pixels>>>;

/// What one window's status dot draws: where, the node's link, and how it breathes.
#[derive(Clone, PartialEq)]
pub(crate) struct DotDrawn {
    pub(crate) slot: Option<Bounds<Pixels>>,
    pub(crate) link: Link,
    pub(crate) motion: bool,
    pub(crate) dark: bool,
}

/// The entities a window's status dot is derived from.
#[derive(Clone)]
pub(crate) struct DotSources {
    pub(crate) slot: Entity<DotSlot>,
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
            slot: *reads.read(&self.slot).get(),
            link: match session.connecting {
                true => Link::Connected,
                false => reads.read(&self.rail).link_shown(&session.link),
            },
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
