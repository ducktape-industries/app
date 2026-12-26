//! Which screen the console shows: a launcher step, or the desk. Written
//! by `Session`'s and `Account`'s methods.

use crate::backend::Retype;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Screen {
    #[default]
    Connect,
    /// The key step; `awaiting` the node's word on its account.
    Unlock {
        awaiting: bool,
    },
    /// A new recovery key's words, then the three `AccountState::quiz` asks back.
    Phrase,
    Recover {
        retype: Option<Retype>,
    },
    /// A new network founded from this app: each of its screens drawn from the founding's stage.
    Founding,
    Account {
        step: AccountStep,
    },
    /// Where the programs sit on this device: asked once, in place of the
    /// desk, while no layout is chosen (`Account::show`).
    Layout,
    Desk,
}

impl Screen {
    /// Whether this is a screen the person is on, rather than what stands while the app finds out which to show.
    pub fn stands(self, connecting: bool) -> bool {
        match self {
            Self::Connect => !connecting,
            Self::Unlock { awaiting } => !awaiting,
            _ => true,
        }
    }
}

/// The account step's sub-step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountStep {
    /// Naming a new account.
    Name,
    /// Showing a code for another device to approve.
    Link,
    /// A passkey ceremony in the browser.
    Passkey,
}
