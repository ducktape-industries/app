//! What a person reads of notifications on this device: what the device itself does not let through, said once, and of
//! each network what is its own.
use ducktape_host::locale::{Phrase, Tongue, Words};

/// The device a shell runs on, by the word a person has for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Phone,
    Browser,
    Mac,
}

impl Kind {
    pub(crate) fn takes_pushes(self) -> bool {
        self != Kind::Mac
    }

    /// The heading where this device did not keep what notices need.
    pub(crate) fn kept_nothing(self, tongue: Tongue) -> Option<Words> {
        match self {
            Kind::Phone => Some(say!(tongue, notices_not_set_up_on_this_phone)),
            Kind::Browser => Some(say!(tongue, notices_not_set_up_in_this_browser)),
            Kind::Mac => None,
        }
    }
}

/// The notice whose press has a browser ask whether notices show.
pub(crate) fn offered() -> [Phrase; 2] {
    [
        phrase!(get_notifications_in_this_browser),
        phrase!(open_this_notice_and_allow_them),
    ]
}

/// Whether one network's notices come to this device, as far as that network goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notices {
    /// The network holds this device's enrollment.
    On,
    /// Being asked for now.
    Setting,
    /// The network did not answer: asked again once the app is back in front.
    Waiting,
    /// This device's own store or key said no, in its own words, before the network was asked.
    Unkept(Phrase),
    Off(Off),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Off {
    /// The network runs no push, or chose no sender for it.
    NoPush,
    /// No provider reaches this device for it.
    NoAddress,
    /// This device's key is on no account there.
    NoAccount,
    /// The network said no in its own words, or this device keeps no key it was asked for as.
    Refused(Phrase),
}

/// What this device does not let through, whichever network sent it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The person turned notices off in the device's settings.
    Off,
    /// The person was not asked yet.
    Unasked,
}

impl Refusal {
    /// Its heading, what it means, and the words of the press that ends it.
    pub(crate) fn says(self, kind: Kind, tongue: Tongue) -> [Words; 3] {
        match (self, kind) {
            (Refusal::Off, Kind::Phone) => [
                say!(tongue, notices_are_off_on_this_phone),
                say!(tongue, nothing_shows_on_this_phone),
                say!(tongue, open_phone_settings),
            ],
            (Refusal::Off, Kind::Browser) => [
                say!(tongue, notices_are_off_in_this_browser),
                say!(tongue, allow_them_in_the_browsers_settings),
                say!(tongue, open_settings),
            ],
            (Refusal::Off, Kind::Mac) => [
                say!(tongue, notices_are_off_on_this_mac),
                say!(tongue, only_the_bell_counts_them),
                say!(tongue, open_system_settings),
            ],
            (Refusal::Unasked, Kind::Phone) => [
                say!(tongue, this_phone_has_not_allowed_notices),
                say!(tongue, once_allowed_they_come_with_ducktape_closed),
                say!(tongue, allow),
            ],
            (Refusal::Unasked, Kind::Browser) => [
                say!(tongue, this_browser_has_not_allowed_notices),
                say!(tongue, once_allowed_they_come_with_the_tab_closed),
                say!(tongue, allow),
            ],
            (Refusal::Unasked, Kind::Mac) => [
                say!(tongue, this_mac_has_not_allowed_notices),
                say!(tongue, once_allowed_they_show_whose_they_are),
                say!(tongue, allow),
            ],
        }
    }
}

impl Notices {
    pub fn brief(&self, tongue: Tongue) -> Option<Words> {
        Some(match self {
            Notices::On | Notices::Setting | Notices::Off(Off::NoAccount) => return None,
            Notices::Waiting => say!(tongue, not_answering),
            Notices::Unkept(_) | Notices::Off(_) => say!(tongue, no_notifications),
        })
    }

    /// Whether it is so whatever this device lets through: a browser that was not allowed has no address either.
    pub(crate) fn stands_alone(&self) -> bool {
        matches!(
            self,
            Notices::Off(Off::NoPush | Off::NoAccount | Off::Refused(_))
        )
    }

    pub fn says(&self, tongue: Tongue) -> Words {
        match self {
            Notices::On => say!(tongue, notifications_come_here),
            Notices::Setting => say!(tongue, setting_up_notifications),
            Notices::Waiting => say!(tongue, network_is_not_answering),
            Notices::Unkept(why) => say!(tongue, device_store_said_no, why),
            Notices::Off(Off::NoPush) => say!(tongue, network_has_no_server_that_sends_them),
            Notices::Off(Off::NoAddress) => say!(tongue, network_cannot_send_to_this_device),
            Notices::Off(Off::NoAccount) => say!(tongue, device_is_on_no_account_here),
            Notices::Off(Off::Refused(why)) => say!(tongue, network_refused_notices, why),
        }
    }
}
