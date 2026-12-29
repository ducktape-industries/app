//! What one window's root lays out and keys by, derived at the top: the screen, whether a dialog
//! holds the keys, the ink, the chrome's side and width, whether the desk waits on the key,
//! where its mark stands in it and which, and whether a network the app holds takes an ask.
use super::nets::AskedNets;
use super::{Account, Desk, Known, Overlay, Overlays, Prefs, Rail, Screen, Session, Slice};
use crate::runtime::ProgramList;
use crate::shell::WindowKind;
use crate::shell::layouts::DrawnLayout;
use ducktape_host::render::{MarkStands, Worn};
use ducktape_host::session::{Derived, Reads};
use gpui_kit::{App, AppContext as _, Entity};

/// What one window's root draws.
#[derive(Clone, PartialEq)]
pub(crate) struct RootDrawn {
    pub(crate) on_desk: bool,
    pub(crate) overlaid: bool,
    pub(crate) dialog: bool,
    pub(crate) layout: DrawnLayout,
    pub(crate) dark: bool,
    pub(crate) motion: bool,
    pub(crate) mark: MarkStands,
    pub(crate) worn: Worn,
    pub(crate) sidebar_width: Option<f32>,
    pub(crate) waits_on_key: bool,
    pub(crate) asks: bool,
}

/// The entities a window's root is derived from.
#[derive(Clone)]
pub(crate) struct RootSources {
    pub(crate) kind: WindowKind,
    pub(crate) screen: Entity<Slice<Screen>>,
    pub(crate) desk: Entity<Desk>,
    pub(crate) rail: Entity<Rail>,
    pub(crate) overlays: Entity<Overlays>,
    pub(crate) prefs: Entity<Slice<Prefs>>,
    pub(crate) layout: Entity<Derived<DrawnLayout>>,
    pub(crate) account: Entity<Account>,
    pub(crate) session: Entity<Session>,
    pub(crate) known: Entity<Known>,
    pub(crate) asked_nets: Entity<AskedNets>,
}

impl RootSources {
    fn drawn(&self, reads: &Reads) -> RootDrawn {
        let prefs = reads.read(&self.prefs).get();
        let open = reads.read(&self.overlays).get();
        let waits_on_key =
            reads.read(&self.account).get().desk_waits_on_key() && !self.shows_the_apps_own(reads);
        RootDrawn {
            on_desk: *reads.read(&self.screen).get() == Screen::Desk,
            overlaid: open.is_some(),
            dialog: open.is_some_and(Overlay::covers),
            layout: *reads.read(&self.layout).get(),
            dark: prefs.dark(),
            motion: prefs.motion,
            mark: self.mark(waits_on_key, reads),
            worn: (reads.read(&self.known).get()).worn_in(reads.read(&self.session).get()),
            sidebar_width: prefs.sidebar_width,
            waits_on_key,
            asks: !reads.read(&self.asked_nets).get().is_empty(),
        }
    }

    fn shows_the_apps_own(&self, reads: &Reads) -> bool {
        let is_of_its_own = matches!(self.kind, WindowKind::View(_));
        is_of_its_own && !reads.read(&self.desk).get().needs_programs()
    }

    fn mark(&self, waits_on_key: bool, reads: &Reads) -> MarkStands {
        let rail = reads.read(&self.rail);
        if rail.recalls() {
            return MarkStands::OverTheWindow;
        }
        let unlisted = rail.rows().is_empty() && rail.list() != ProgramList::Read;
        if !unlisted || waits_on_key {
            return MarkStands::InItsPlace;
        }
        let desk = reads.read(&self.desk).get();
        match desk.front().is_none() || desk.unread() {
            true => MarkStands::InTheMiddle,
            false => MarkStands::InItsPlace,
        }
    }

    pub(crate) fn derive(self, cx: &mut App) -> Entity<Derived<RootDrawn>> {
        cx.new(|cx| {
            let read = self.clone();
            Derived::new(move |reads| read.drawn(reads), cx)
        })
    }
}
