//! What this device knows of why the node in hand does not answer while the app reaches for it again, and the words every
//! shell and view says it in. Never more than was found out: a computer asleep, off or offline looks the same from here.

use crate::runtime::{civil, local_offset, minute, notify, time_of_day};
use ducktape_locale::{Tongue, Words};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Silence {
    /// No more than that it does not answer.
    #[default]
    Unexplained,
    /// What says where nodes are does not find its computer: it is asleep, off or offline.
    Absent {
        /// The wall second it last answered this device, where that is known.
        answered: Option<i64>,
    },
    /// Its computer was found, and a network between it and this device let nothing through.
    Barred,
    /// Nothing that says where it is answers.
    Unlisted,
    /// This device is offline.
    Offline,
}

impl Silence {
    /// It beside the network's name; none where nothing is known.
    pub fn caption(&self, network: &str, t: Tongue) -> Option<Words> {
        match self {
            Self::Unexplained => None,
            Self::Absent { .. } => Some(say!(t, its_computer_doesnt_answer)),
            Self::Barred => Some(say!(t, link_is_blocked)),
            Self::Unlisted => Some(say!(t, cant_look_network_up, network)),
            Self::Offline => Some(say!(t, this_device_is_offline_now, device = device(t))),
        }
    }

    /// [`Silence::caption`] where there is room to say since when.
    pub fn caption_in_full(&self, network: &str, t: Tongue) -> Option<Words> {
        let Self::Absent { answered: Some(at) } = self else {
            return self.caption(network, t);
        };
        let when = Moment::of(*at, t).said;
        Some(say!(t, its_computer_hasnt_answered_since, when))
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
            Self::Absent { answered } => {
                let last = answered.map(|at| Moment::of(at, t).last_answered(t));
                let why = say!(t, it_is_asleep_off_or);
                let next = say!(t, once_it_is_back_network, network);
                let note = [Some(why), last, Some(next)].into_iter().flatten();
                (
                    say!(t, networks_computer_doesnt_answer, network),
                    Words::joined(note, " "),
                )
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
struct Moment {
    is_today: bool,
    said: Words,
}

impl Moment {
    fn of(at: i64, t: Tongue) -> Self {
        Self::seen(at, notify::wall(), t)
    }

    fn seen(at: i64, now: i64, t: Tongue) -> Self {
        let here = |second: i64| {
            u64::try_from(second.saturating_add(local_offset(second))).unwrap_or_default()
        };
        let (at, now) = (here(at), here(now));
        let is_today = civil(at) == civil(now);
        let said = match is_today {
            true => time_of_day(at, t),
            false => minute(at, t),
        };
        Self { is_today, said }
    }

    fn last_answered(self, t: Tongue) -> Words {
        match self.is_today {
            true => say!(t, it_last_answered_at, when = self.said),
            false => say!(t, it_last_answered_on, when = self.said),
        }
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
        let said = |now: i64, t: Tongue| {
            let moment = Moment::seen(at, now, t);
            (moment.said.to_string(), moment.last_answered(t).to_string())
        };
        let (when, last) = said(at + 3_600, Tongue::ENGLISH);
        assert_eq!(when, "12:00 PM");
        assert_eq!(last, "It last answered at 12:00 PM.");
        assert_eq!(said(at, Tongue::brought("ko")).0, "오후 12:00");
        let (when, last) = said(at + DAY, Tongue::ENGLISH);
        assert_eq!(when, "4 Oct, 12:00 PM");
        assert_eq!(last, "It last answered on 4 Oct, 12:00 PM.");
    }
}
