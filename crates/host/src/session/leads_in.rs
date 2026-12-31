//! What gets another device to this network to join its person's account.
use super::{Account, AccountState, Session};
use crate::backend::LeadBy;
use crate::locale::{Tongue, Words};
use crate::runtime::menus::{Page, Placed};

/// What another device of the same person opens to come here: a link opens Ducktape there, an address any browser too.
#[derive(Clone, Debug, PartialEq)]
pub struct Brings {
    pub opens: String,
    pub by: LeadBy,
}

impl Brings {
    /// How an address is opened there. A link's way over is each shell's own to say, since it hands links on its own way.
    pub fn by_address(&self, t: Tongue) -> Option<Words> {
        matches!(self.by, LeadBy::Address).then(|| say!(t, open_address_on_new_device))
    }
}

/// What "Add a device" shows: how far letting one in has come, what brings it here, and who else there is to bring in.
#[derive(Clone, Debug, PartialEq)]
pub struct Adding {
    pub account: AccountState,
    pub network: String,
    /// What the new device opens, where anything brings one here.
    pub brings: Option<Brings>,
    pub is_the_one_device: bool,
    pub adds_a_computer: Option<Page>,
    pub invites: Option<Page>,
}

impl Adding {
    /// What leads into the network is kept with the networks this device knows, so it is new as those move too.
    pub fn of(session: &Session, account: &Account, placed: &Placed) -> Self {
        Self {
            account: account.get().clone(),
            network: session.get().network.clone(),
            brings: session.brings_a_device(),
            is_the_one_device: account.is_the_one_device(),
            adds_a_computer: placed.adds_a_computer,
            invites: placed.invites,
        }
    }

    /// What brings the new device here where this one knows neither a link nor an address that does.
    pub fn by_an_invite(&self, t: Tongue) -> Words {
        let network = &self.network;
        say!(t, open_invite_on_new_device, network)
    }
}
