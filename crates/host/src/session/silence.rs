//! What this device knows of why the node in hand does not answer while the app reaches for it again, and the words every
//! shell and view says it in. Never more than was found out: a computer asleep, off or offline looks the same from here.

use crate::runtime::{civil, local_offset, minute, notify, time_of_day};
use ducktape_locale::{Tongue, Words};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Silence {
    /// No more than that it does not answer.
    #[default]
    Unexplained,
    /// It was asked again and did not answer that either.
    Unanswered(LastReply),
    /// What says where nodes are does not find its computer: it is asleep, off or offline.
    Absent { answered: Option<LastReply> },
    /// Its computer was found, and a network between it and this device let nothing through.
    Barred,
    /// Nothing that says where it is answers.
    Unlisted,
    /// This device is offline.
    Offline,
}

/// When the node in hand last answered this device, by wall second, and who that was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastReply {
    pub(super) at: i64,
    pub(super) by: Responder,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Responder {
    /// The one computer that keeps the network, by its name where it has one.
    Computer(Option<String>),
    /// One of several, or nobody knows how many there are.
    Network,
}

impl LastReply {
    fn said(&self, network: &str, t: Tongue) -> Words {
        let when = moment(self.at, t);
        match &self.by {
            Responder::Computer(Some(computer)) => {
                say!(t, no_reply_since_from_computer, when, computer)
            }
            Responder::Computer(None) => {
                say!(t, no_reply_since_from_networks_computer, when, network)
            }
            Responder::Network => say!(t, no_reply_since_from_network, when, network),
        }
    }
}

impl Silence {
    /// It beside the network's name; none where nothing is known.
    pub fn caption(&self, network: &str, t: Tongue) -> Option<Words> {
        match self {
            Self::Unexplained => None,
            Self::Unanswered(last) => Some(say!(t, no_reply_since, when = moment(last.at, t))),
            Self::Absent { .. } => Some(say!(t, its_computer_doesnt_answer)),
            Self::Barred => Some(say!(t, link_is_blocked)),
            Self::Unlisted => Some(say!(t, cant_look_network_up, network)),
            Self::Offline => Some(say!(t, this_device_is_offline_now, device = device(t))),
        }
    }

    /// [`Silence::caption`] where there is room to say since when.
    pub fn caption_in_full(&self, network: &str, t: Tongue) -> Option<Words> {
        match self {
            Self::Unanswered(last)
            | Self::Absent {
                answered: Some(last),
            } => Some(last.said(network, t)),
            _ => self.caption(network, t),
        }
    }

    pub fn in_short(&self, t: Tongue) -> Option<Words> {
        matches!(self, Self::Unanswered(_)).then(|| say!(t, no_reply))
    }

    pub fn meanwhile(t: Tongue) -> Words {
        say!(t, unsent_changes_stay_here)
    }

    /// Why and what comes next, under [`Silence::caption`].
    pub fn why(&self, network: &str, t: Tongue) -> Option<Words> {
        let (_, why) = self.says(network, t);
        (*self != Self::Unexplained).then_some(why)
    }

    /// That `network` does not open, then why and what comes next.
    pub fn says(&self, network: &str, t: Tongue) -> (Words, Words) {
        match self {
            Self::Unexplained => (
                say!(t, cant_connect_to_network_right, network),
                say!(t, it_opens_by_itself_once_it),
            ),
            Self::Unanswered(last) => (
                last.said(network, t),
                say!(t, once_it_is_back_network, network),
            ),
            Self::Absent { answered } => {
                let why = say!(t, it_is_asleep_off_or);
                let next = say!(t, once_it_is_back_network, network);
                let title = (answered.as_ref()).map_or_else(
                    || say!(t, networks_computer_doesnt_answer, network),
                    |last| last.said(network, t),
                );
                (title, Words::joined([why, next], " "))
            }
            Self::Barred => (
                say!(t, no_way_through_to_network, network),
                say!(t, its_computer_is_on_but),
            ),
            Self::Unlisted => (
                say!(t, cant_find_out_where_network, network),
                say!(t, server_that_tells_where_it),
            ),
            Self::Offline => (
                say!(t, this_device_is_offline_now, device = device(t)),
                say!(t, once_it_is_back_online, network),
            ),
        }
    }
}

fn device(t: Tongue) -> Words {
    crate::contract::os().facts().device_noun.said(t)
}

/// A second as a person says it: its time of day alone while that day lasts.
fn moment(at: i64, t: Tongue) -> Words {
    moment_seen(at, notify::wall(), t)
}

pub(super) fn here(second: i64) -> u64 {
    u64::try_from(second.saturating_add(local_offset(second))).unwrap_or_default()
}

fn moment_seen(at: i64, now: i64, t: Tongue) -> Words {
    let (at, now) = (here(at), here(now));
    match civil(at) == civil(now) {
        true => time_of_day(at, t),
        false => minute(at, t),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400;

    fn noon_here() -> i64 {
        let today = 20_000 * DAY + 12 * 3_600;
        today - local_offset(today)
    }

    #[test]
    fn each_silence_reads_apart_and_says_no_more_than_was_found_out() {
        let silences = [
            Silence::Unexplained,
            Silence::Unanswered(LastReply {
                at: noon_here(),
                by: Responder::Network,
            }),
            Silence::Absent { answered: None },
            Silence::Barred,
            Silence::Unlisted,
            Silence::Offline,
        ];
        for t in [Tongue::ENGLISH, Tongue::brought("ko")] {
            let mut said: Vec<String> = (silences.iter())
                .map(|silence| {
                    let (title, note) = silence.says("home-net", t);
                    format!("{title}. {note}")
                })
                .collect();
            said.sort();
            said.dedup();
            assert_eq!(
                said.len(),
                silences.len(),
                "two of them read alike: {said:?}"
            );
        }
        let (title, note) = Silence::Absent { answered: None }.says("home-net", Tongue::ENGLISH);
        assert_eq!(title, "home-net's computer doesn't answer");
        assert_eq!(
            note,
            "It is asleep, off or not on the internet. Once it is back, home-net opens by itself."
        );
        assert_eq!(
            Silence::Unexplained.caption("home-net", Tongue::ENGLISH),
            None
        );
    }

    #[test]
    fn the_day_is_said_only_once_it_is_over() {
        let at = noon_here();
        let said = |now: i64, t: Tongue| moment_seen(at, now, t).to_string();
        assert_eq!(said(at + 3_600, Tongue::ENGLISH), "12:00 PM");
        assert_eq!(said(at, Tongue::brought("ko")), "오후 12:00");
        assert_eq!(said(at + DAY, Tongue::ENGLISH), "4 Oct, 12:00 PM");
    }

    #[test]
    fn a_computer_is_named_only_where_it_alone_keeps_the_network() {
        let at = noon_here();
        let when = moment(at, Tongue::ENGLISH);
        let said = |by: Responder| {
            let last = LastReply { at, by };
            let absent = Silence::Absent {
                answered: Some(last.clone()),
            };
            let unanswered = Silence::Unanswered(last);
            let in_full = unanswered.caption_in_full("shop", Tongue::ENGLISH);
            assert_eq!(in_full, absent.caption_in_full("shop", Tongue::ENGLISH));
            assert_eq!(in_full, Some(unanswered.says("shop", Tongue::ENGLISH).0));
            in_full.unwrap().to_string()
        };
        let named = Responder::Computer(Some("press".into()));
        assert_eq!(
            said(named),
            format!("No reply since {when} from the computer “press”")
        );
        assert_eq!(
            said(Responder::Computer(None)),
            format!("No reply since {when} from shop's computer")
        );
        assert_eq!(
            said(Responder::Network),
            format!("No reply since {when} from shop")
        );
    }
}
