//! What one window's footer draws, derived at the top: the node lost (once past Connect) and a
//! passing toast, and the ink they are drawn in.
use super::{Prefs, Screen, Session, Slice, Toast};
use ducktape_host::session::{Derived, Link, Reads};
use gpui_kit::{App, AppContext as _, Entity};

/// What one window's footer draws.
#[derive(Clone, PartialEq)]
pub(crate) struct ToastDrawn {
    pub(crate) lost: Option<(String, String)>,
    pub(crate) toast: String,
    pub(crate) dark: bool,
    pub(crate) motion: bool,
}

/// The entities a window's footer is derived from.
#[derive(Clone)]
pub(crate) struct ToastSources {
    pub(crate) toast: Entity<Toast>,
    pub(crate) session: Entity<Session>,
    pub(crate) screen: Entity<Slice<Screen>>,
    pub(crate) prefs: Entity<Slice<Prefs>>,
}

impl ToastSources {
    fn drawn(&self, reads: &Reads) -> ToastDrawn {
        let (session, prefs) = (
            reads.read(&self.session).get(),
            reads.read(&self.prefs).get(),
        );
        let shown = *reads.read(&self.screen).get() != Screen::Connect;
        let lost = match &session.link {
            Link::Disconnected(why) if shown => Some((session.network.clone(), why.clone())),
            _ => None,
        };
        ToastDrawn {
            lost,
            toast: reads.read(&self.toast).get().clone(),
            dark: prefs.dark(),
            motion: prefs.motion,
        }
    }

    pub(crate) fn derive(self, cx: &mut App) -> Entity<Derived<ToastDrawn>> {
        cx.new(|cx| {
            let read = self.clone();
            Derived::new(move |reads| read.drawn(reads), cx)
        })
    }
}
