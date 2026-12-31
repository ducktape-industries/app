//! What one window's root lays out and keys by, derived at the top: the screen, whether a dialog
//! holds the keys, the ink, the chrome's side and width, what stands for the desk until the key is
//! open and what for a network that is over, where its mark stands in it and which, and whether a
//! network the app holds takes an ask.
use super::nets::AskedNets;
use super::{Account, Desk, Known, Overlay, Overlays, Prefs, Rail, Screen, Session, Slice};
use crate::backend::KeySeat;
use crate::runtime::ProgramList;
use crate::shell::WindowKind;
use crate::shell::layouts::DrawnLayout;
use ducktape_host::render::{MarkStands, Worn};
use ducktape_host::session::{
    Derived, Left, LocalNodes, Over, Reads, TakingBack, Teardown, keeps_networks,
};
use ducktape_host::teardown::Chain;
use gpui_kit::{App, AppContext as _, Entity};

/// What stands in the desk's place while this device's key is not open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum KeyStep {
    /// The system was asked for the key.
    Opening,
    /// The key is put away, and this window is not the one that signs in.
    Locked { network: String },
}

/// How the network that is over goes off this computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Removes {
    /// Whether this computer keeps a node of it is still read.
    Unread,
    Forgets,
    /// Its computers may still answer, so the person is asked.
    AsksToForget,
    /// The app keeps a node of it here, which goes by being ended.
    EndsItsNode,
}

/// What stands for the network in use once it is over.
#[derive(Clone, PartialEq)]
pub(crate) struct EndedDrawn {
    pub(crate) over: Over,
    pub(crate) removes: Option<Removes>,
    pub(crate) taking_back: Option<TakingBack>,
}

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
    pub(crate) key_step: Option<KeyStep>,
    pub(crate) ended: Option<EndedDrawn>,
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
    pub(crate) local_nodes: Entity<LocalNodes>,
    pub(crate) teardown: Entity<Teardown>,
    pub(crate) asked_nets: Entity<AskedNets>,
}

impl RootSources {
    fn drawn(&self, reads: &Reads) -> RootDrawn {
        let prefs = reads.read(&self.prefs).get();
        let open = reads.read(&self.overlays).get();
        let (key_step, ended) = (self.key_step(reads), self.ended(reads));
        RootDrawn {
            on_desk: *reads.read(&self.screen).get() == Screen::Desk,
            overlaid: open.is_some(),
            dialog: open.is_some_and(Overlay::covers),
            layout: *reads.read(&self.layout).get(),
            dark: prefs.dark(),
            motion: prefs.motion,
            mark: match ended.is_some() {
                true => MarkStands::InItsPlace,
                false => self.mark(key_step.is_some(), reads),
            },
            worn: (reads.read(&self.known).get()).worn_in(reads.read(&self.session).get()),
            sidebar_width: prefs.sidebar_width,
            key_step,
            ended,
            asks: !reads.read(&self.asked_nets).get().is_empty(),
        }
    }

    fn ended(&self, reads: &Reads) -> Option<EndedDrawn> {
        if self.kind != WindowKind::Console {
            return None;
        }
        let known = reads.read(&self.known).get();
        let session = reads.read(&self.session).get();
        let nodes = reads.read(&self.local_nodes).shown();
        let (screen, list) = (
            *reads.read(&self.screen).get(),
            reads.read(&self.rail).list(),
        );
        let over = Over::of(screen, (known, session), list, &nodes)?;
        let removes = match (nodes.read, over.is_kept_here) {
            (false, _) => Removes::Unread,
            (true, true) => Removes::EndsItsNode,
            (true, false) if over.left == Left::Gone => Removes::Forgets,
            (true, false) => Removes::AsksToForget,
        };
        let chain = Chain::from(&over.network);
        let taking_back = reads.read(&self.teardown).get().taking_back.clone();
        Some(EndedDrawn {
            over,
            removes: keeps_networks().then_some(removes),
            taking_back: taking_back.filter(|taking| taking.of == chain),
        })
    }

    fn key_step(&self, reads: &Reads) -> Option<KeyStep> {
        let account = reads.read(&self.account).get();
        let is_of_its_own = matches!(self.kind, WindowKind::View(_));
        let shows_the_apps_own = is_of_its_own && !reads.read(&self.desk).get().needs_programs();
        if shows_the_apps_own {
            return None;
        }
        let console_signs_in = matches!(*reads.read(&self.screen).get(), Screen::Unlock { .. });
        let signs_in_elsewhere = is_of_its_own && console_signs_in;
        if !signs_in_elsewhere {
            return account.desk_waits_on_key().then_some(KeyStep::Opening);
        }
        match account.key {
            KeySeat::Open(_) => None,
            KeySeat::Opening => Some(KeyStep::Opening),
            _ => Some(KeyStep::Locked {
                network: reads.read(&self.session).get().network.clone(),
            }),
        }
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
