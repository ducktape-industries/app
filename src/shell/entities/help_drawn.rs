//! What Help in a pane draws, derived at the top: whether the account is new here, whether its
//! recovery words open old messages, the ink, the layout the chrome is drawn in, and whether a
//! network the app holds takes an ask.
use super::nets::AskedNets;
use super::{Account, Prefs, Slice};
use crate::shell::layouts::DrawnLayout;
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
}

/// The entities Help in a pane is derived from.
#[derive(Clone)]
pub(crate) struct HelpSources {
    pub(crate) account: Entity<Account>,
    pub(crate) prefs: Entity<Slice<Prefs>>,
    pub(crate) layout: Entity<Derived<DrawnLayout>>,
    pub(crate) asked_nets: Entity<AskedNets>,
}

impl HelpSources {
    fn drawn(&self, reads: &Reads) -> HelpDrawn {
        let prefs = reads.read(&self.prefs).get();
        let account = reads.read(&self.account).get();
        HelpDrawn {
            welcome: account.welcome,
            words_open_messages: account.recovery.open_messages,
            dark: prefs.dark(),
            layout: *reads.read(&self.layout).get(),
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
