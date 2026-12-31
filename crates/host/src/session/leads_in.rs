//! What tells a person where the network in hand is and what they bring others there by, the same in every shell: its
//! link or its web address, what adds another device of theirs, and where they let somebody else in.

use super::{Account, AccountState, KnownState, Session, SessionState, Standing};
use crate::backend::{Lead, LeadBy, WayThere};
use crate::locale::{Tongue, Words};
use crate::runtime::menus::{Page, Placed};

/// What stands beside it wherever it is shown: what it is called, and who gets in by it.
impl Lead {
    pub fn title(&self, t: Tongue) -> Words {
        match self.by {
            LeadBy::Link => say!(t, network_link),
            LeadBy::Address => say!(t, web_address),
        }
    }

    pub fn does(&self, t: Tongue) -> Words {
        match (self.by, self.anyone_joins) {
            (LeadBy::Link, Some(true)) => say!(t, type_it_on_any_phone_where_anyone_joins),
            (LeadBy::Link, Some(false) | None) => say!(t, type_it_on_any_phone),
            (LeadBy::Address, Some(true)) => say!(t, open_it_in_any_browser_where_anyone_joins),
            (LeadBy::Address, Some(false)) => say!(t, open_it_in_any_browser_by_invite),
            (LeadBy::Address, None) => say!(t, open_it_in_any_browser),
        }
    }
}

/// What stands under the network's name.
#[derive(Clone, Debug, PartialEq)]
pub struct LeadsIn {
    pub network: String,
    pub way_there: WayThere,
    /// The person is on an account here, which adds another device of theirs.
    pub adds_a_device: bool,
    /// Where they let somebody else in.
    pub invites: Option<Page>,
}

impl LeadsIn {
    pub fn of(
        session: &SessionState,
        known: &KnownState,
        account: &AccountState,
        placed: &Placed,
    ) -> Self {
        let is_on_an_account = matches!(account.standing(), Standing::Account(..));
        Self {
            network: session.network.clone(),
            way_there: known.lead_to(&session.connected_rpc),
            adds_a_device: is_on_an_account,
            invites: placed.invites.filter(|_| is_on_an_account),
        }
    }

    /// What it is called in a list, whether anything leads there or not.
    pub fn title(&self, t: Tongue) -> Words {
        match self.way_there.lead() {
            Some(lead) => lead.title(t),
            None => say!(t, network_link),
        }
    }

    /// What stands in place of a lead where this device knows none: that nothing leads any device here, or that it did
    /// not hear yet, and to whoever is on an account, what works instead.
    pub fn without_a_lead(&self, t: Tongue) -> (Words, Option<Words>) {
        let network = &self.network;
        let instead = self.adds_a_device.then(|| say!(t, these_two_show_how));
        let is_unheard = self.way_there == WayThere::Unheard;
        let says = match is_unheard {
            true => say!(t, link_of_network_is_unheard, network),
            false => say!(t, network_has_no_link_yet, network),
        };
        (says, instead)
    }
}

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
