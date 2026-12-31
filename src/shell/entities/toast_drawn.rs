//! What one window says of the node and of what a person pressed, derived at the top: the node lost (past Connect,
//! where neither the key screen, the chrome nor the desk in its programs' place says it, nor that the network is over),
//! the failure, what was done, whether a question needs their room, and their ink; and the room the first two take from
//! the window's other layers.
use super::{Account, Known, Prefs, Questions, Rail, Screen, Session, Slice, Toast, waited};
use crate::shell::{WindowKey, WindowKind};
use ducktape_host::locale::Phrase;
use ducktape_host::session::{Derived, Link, Reads};
use gpui_kit::{App, AppContext as _, Entity};
use std::cell::Cell;
use std::rc::Rc;

/// How tall what stands over one window's page is, as last laid out: the root lays it out and
/// writes this before the layers under it are drawn.
#[derive(Clone, Default)]
pub(crate) struct Stands(Rc<Cell<f32>>);

impl Stands {
    pub(crate) fn tall(&self) -> f32 {
        self.0.get()
    }

    pub(crate) fn set(&self, tall: f32) {
        self.0.set(tall);
    }
}

#[derive(Clone, PartialEq)]
pub(crate) struct ToastDrawn {
    pub(crate) lost: Option<(String, Link)>,
    pub(crate) standing: Phrase,
    pub(crate) passing: Phrase,
    pub(crate) waits_on_a_yes: bool,
    pub(crate) dark: bool,
    pub(crate) motion: bool,
}

/// The entities a window's notices are derived from.
#[derive(Clone)]
pub(crate) struct ToastSources {
    pub(crate) key: WindowKey,
    pub(crate) kind: WindowKind,
    pub(crate) questions: Entity<Slice<Questions>>,
    pub(crate) toast: Entity<Toast>,
    pub(crate) session: Entity<Session>,
    pub(crate) rail: Entity<Rail>,
    pub(crate) screen: Entity<Slice<Screen>>,
    pub(crate) account: Entity<Account>,
    pub(crate) prefs: Entity<Slice<Prefs>>,
    pub(crate) known: Entity<Known>,
}

impl ToastSources {
    fn drawn(&self, reads: &Reads) -> ToastDrawn {
        let (session, prefs) = (
            reads.read(&self.session).get(),
            reads.read(&self.prefs).get(),
        );
        let said_by_the_window = match (self.kind, reads.read(&self.screen).get()) {
            (_, Screen::Connect) | (WindowKind::Console, Screen::Desk) => true,
            (_, Screen::Unlock { awaiting }) => {
                let account = reads.read(&self.account).get();
                waited(account, &session.link, *awaiting).is_some()
            }
            _ => reads.read(&self.rail).says_away(&session.link),
        };
        let is_over = reads.read(&self.known).get().end_in(session).is_some();
        let said_here = session.link.given_up() && !said_by_the_window && !is_over;
        let lost = said_here.then(|| (session.network.clone(), session.link.clone()));
        let toast = reads.read(&self.toast);
        let questions = reads.read(&self.questions).get();
        ToastDrawn {
            lost,
            standing: toast.standing().clone(),
            passing: toast.passing().clone(),
            waits_on_a_yes: questions.asked_in.contains(&self.key),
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
