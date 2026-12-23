//! What Help in a pane draws, derived at the top: whether the account is new here, the ink, the
//! layout the chrome is drawn in, and whether a network the app holds takes an ask.
use super::nets::AskedNets;
use super::{Account, Prefs, Slice};
use ducktape_host::session::{Derived, Reads};
use gpui_kit::{App, AppContext as _, Entity};

/// What Help in a pane draws.
#[derive(Clone, PartialEq)]
pub(crate) struct HelpDrawn {
    pub(crate) welcome: bool,
    pub(crate) dark: bool,
    pub(crate) layout: crate::backend::Layout,
    pub(crate) asks: bool,
}

/// The entities Help in a pane is derived from.
#[derive(Clone)]
pub(crate) struct HelpSources {
    pub(crate) account: Entity<Account>,
    pub(crate) prefs: Entity<Slice<Prefs>>,
    pub(crate) asked_nets: Entity<AskedNets>,
}

impl HelpSources {
    fn drawn(&self, reads: &Reads) -> HelpDrawn {
        let prefs = reads.read(&self.prefs).get();
        HelpDrawn {
            welcome: reads.read(&self.account).get().welcome,
            dark: prefs.dark(),
            layout: prefs.layout_or_default(),
            asks: !reads.read(&self.asked_nets).get().is_empty(),
        }
    }

    pub(crate) fn derive(self, cx: &mut App) -> Entity<Derived<HelpDrawn>> {
        cx.new(|cx| {
            let read = self.clone();
            Derived::new(move |reads| read.drawn(reads), cx)
        })
    }
}
