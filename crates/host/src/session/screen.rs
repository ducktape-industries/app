//! Which screen the console shows: a launcher step, or the desk. Written
//! by `Session`'s and `Account`'s methods.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Screen {
    #[default]
    Connect,
    /// The key step; `awaiting` the node's word on its account.
    Unlock {
        awaiting: bool,
    },
    /// A new recovery key's words, then (`quiz`) the three typed back.
    Phrase {
        quiz: Option<[usize; 3]>,
    },
    Recover,
    /// Where a new network's node runs: this computer or another.
    Where,
    /// The node being installed on this computer.
    Installing,
    /// Setting a new node up: its address and the code it printed.
    Setup,
    /// Founding the network the node was set up for.
    Found,
    Programs,
    Start,
    /// The founded network's services and routes being set up.
    Founding,
    /// The model accounts on the node in hand.
    Models,
    Account {
        step: AccountStep,
    },
    /// Where the programs sit on this device: asked once, in place of the
    /// desk, while no layout is chosen (`Account::show`).
    Layout,
    Desk,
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
