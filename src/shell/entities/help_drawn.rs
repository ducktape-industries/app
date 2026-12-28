//! What Help in a pane draws, derived at the top: whether the account is new here, whether its
//! recovery words open old messages, the ink, the layout the chrome is drawn in, whether a network
//! the app holds takes an ask, and what the programs of the network in hand say of themselves.
use super::nets::AskedNets;
use super::{Account, Prefs, Rail, Slice};
use crate::shell::layouts::DrawnLayout;
use ducktape_host::runtime::menus::Help;
use ducktape_host::session::{Derived, Reads};
use gpui_kit::{App, AppContext as _, Entity};

/// What Help in a pane draws.
#[derive(Clone, PartialEq)]
pub(crate) struct HelpDrawn {
    pub(crate) welcome: bool,
    pub(crate) words_open_messages: bool,
    pub(crate) dark: bool,
    pub(crate) layout: DrawnLayout,
    pub(crate) asks: bool,
    /// What the view in the sidebar says of it, where the window draws one.
    pub(crate) sidebar: Vec<Help>,
    pub(crate) programs: Vec<Help>,
}

/// The entities Help in a pane is derived from.
#[derive(Clone)]
pub(crate) struct HelpSources {
    pub(crate) account: Entity<Account>,
    pub(crate) prefs: Entity<Slice<Prefs>>,
    pub(crate) layout: Entity<Derived<DrawnLayout>>,
    pub(crate) asked_nets: Entity<AskedNets>,
    pub(crate) rail: Entity<Rail>,
}

impl HelpSources {
    fn drawn(&self, reads: &Reads) -> HelpDrawn {
        let prefs = reads.read(&self.prefs).get();
        let account = reads.read(&self.account).get();
        let layout = *reads.read(&self.layout).get();
        let placed = reads.read(&self.rail).placed();
        HelpDrawn {
            welcome: account.welcome,
            words_open_messages: account.recovery.open_messages,
            dark: prefs.dark(),
            layout,
            asks: !reads.read(&self.asked_nets).get().is_empty(),
            sidebar: match layout {
                DrawnLayout::Bar => Vec::new(),
                DrawnLayout::Sidebar | DrawnLayout::Headless => placed.sidebar_help.clone(),
            },
            programs: placed.help.clone(),
        }
    }

    pub(crate) fn derive(self, cx: &mut App) -> Entity<Derived<HelpDrawn>> {
        cx.new(|cx| {
            let read = self.clone();
            Derived::new(move |reads| read.drawn(reads), cx)
        })
    }
}
