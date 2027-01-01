//! How each step of the launcher is left by its own Back button, which a browser's Back presses too.

use super::{Account, Net, Reads, Screen, Session};
use ducktape_host::session::{Course, Linking, courses};
use gpui_kit::App;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WayBack {
    Networks,
    Passkey,
    Link,
    Recovery,
    Profile { before: bool },
    Founding,
}

impl WayBack {
    pub(crate) fn from(net: &Net, reads: &Reads) -> Option<Self> {
        match *reads.read(&net.screen).get() {
            Screen::Unlock { .. } => Some(Self::Networks),
            Screen::Recover { .. } => Some(Self::Recovery),
            Screen::Account { .. } => {
                let account = reads.read(&net.account).get();
                match (account.passkey_waiting, account.link == Linking::Off) {
                    (true, _) => Some(Self::Passkey),
                    (false, false) => Some(Self::Link),
                    (false, true) => None,
                }
            }
            Screen::Founding => {
                let founding = reads.read(&net.founding).get();
                let before = courses(founding).contains(&Course::Back);
                match founding.profile && founding.asks_names() {
                    true => Some(Self::Profile { before }),
                    false => before.then_some(Self::Founding),
                }
            }
            Screen::Connect | Screen::Phrase | Screen::Layout | Screen::Desk => None,
        }
    }

    pub(crate) fn steps(self) -> usize {
        match self {
            Self::Profile { before: true } => 2,
            _ => 1,
        }
    }

    pub(crate) fn take(self, net: &Net, cx: &mut App) {
        match self {
            Self::Networks => net.session.update(cx, Session::disconnect),
            Self::Passkey => net.account.update(cx, Account::passkey_cancel),
            Self::Link => net.account.update(cx, Account::link_cancel),
            Self::Recovery => net.account.update(cx, Account::recover_cancel),
            Self::Profile { .. } => net.founding.update(cx, super::Founding::back_to_workspace),
            Self::Founding => {
                (net.founding).update(cx, |founding, cx| founding.take(Course::Back, cx))
            }
        }
    }
}
