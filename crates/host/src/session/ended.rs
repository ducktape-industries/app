//! How a network ended, as this device keeps it, and the words every shell and view says it in. Unlike a computer that
//! does not answer (`silence.rs`), nobody waits for it: it does not come back.

use super::silence::here;
use super::{
    KnownNetwork, KnownState, Link, LocalNodesShown, Screen, SessionState, Silence, networks_of,
};
use crate::backend::NetworkRecord;
use crate::runtime::{ProgramList, civil, day, minute, notify, time_of_day};
use ducktape_locale::{Tongue, Words};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct End {
    by: By,
    at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum By {
    /// The account this device holds there.
    You,
    Somebody(String),
    Unnamed,
}

impl End {
    pub(super) fn of(record: &NetworkRecord) -> Option<End> {
        let ended = record.ended.as_ref()?;
        let is_you = ended.by.is_some() && ended.by == record.account;
        let by = match (is_you, &ended.name) {
            (true, _) => By::You,
            (false, Some(name)) => By::Somebody(name.clone()),
            (false, None) => By::Unnamed,
        };
        let at = i64::try_from(ended.at / 1000).unwrap_or_default();
        Some(End { by, at })
    }

    pub fn title(network: &str, t: Tongue) -> Words {
        say!(t, network_has_ended, network)
    }

    pub fn says(&self, t: Tongue) -> Words {
        self.says_seen(notify::wall(), t)
    }

    fn says_seen(&self, now: i64, t: Tongue) -> Words {
        let at = here(self.at);
        let is_today = civil(at) == civil(here(now));
        if is_today {
            let when = time_of_day(at, t);
            return match &self.by {
                By::You => say!(t, you_ended_it_today_at, when),
                By::Somebody(person) => say!(t, person_ended_it_today_at, person, when),
                By::Unnamed => say!(t, it_ended_today_at, when),
            };
        }
        let when = minute(at, t);
        match &self.by {
            By::You => say!(t, you_ended_it_on, when),
            By::Somebody(person) => say!(t, person_ended_it_on, person, when),
            By::Unnamed => say!(t, it_ended_on, when),
        }
    }

    pub(super) fn in_a_list(&self, t: Tongue) -> Words {
        say!(t, ended_on, day = day(here(self.at), t))
    }

    pub(super) fn away(&self, network: &str, t: Tongue) -> (Words, Words) {
        (Self::title(network, t), self.says(t))
    }
}

/// What became of what was in a network that is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Left {
    /// This device keeps the network on a computer of its own.
    KeptHere,
    /// It goes with its computers, which still answer or may.
    Going,
    /// This device is online and nothing of the network answers.
    Gone,
}

impl Left {
    fn of(link: &Link) -> Self {
        match link {
            Link::Away(Silence::Unexplained | Silence::Unanswered(_) | Silence::Absent { .. }) => {
                Self::Gone
            }
            Link::Away(Silence::Barred | Silence::Unlisted | Silence::Offline)
            | Link::Connected
            | Link::Unheard
            | Link::Disconnected(_)
            | Link::Unled(_)
            | Link::Down(_) => Self::Going,
        }
    }

    pub fn says(self, t: Tongue) -> Words {
        match self {
            Self::KeptHere => say!(t, copy_on_this_computer_stays),
            Self::Going => say!(t, its_messages_pages_and_files_go),
            Self::Gone => say!(t, its_messages_pages_and_files),
        }
    }
}

/// The network in use once it is over, as a shell shows it in place of what is open of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Over {
    pub network: KnownNetwork,
    pub end: End,
    pub left: Left,
    pub is_kept_here: bool,
    pub can_be_seen: bool,
    pub can_go_on: bool,
}

impl Over {
    pub fn of(
        screen: Screen,
        (known, session): (&KnownState, &SessionState),
        list: ProgramList,
        nodes: &LocalNodesShown,
    ) -> Option<Self> {
        let is_on_the_network = matches!(
            screen,
            Screen::Desk | Screen::Layout | Screen::Unlock { .. }
        );
        if !is_on_the_network {
            return None;
        }
        known.end_in(session)?;
        let mut networks = networks_of(known, session).into_iter();
        let network = networks.find(KnownNetwork::current)?;
        let end = network.ended.clone()?;
        let was_open = matches!(list, ProgramList::Read | ProgramList::AskedAgain);
        let still_answers = session.link == Link::Connected;
        let is_kept_here = nodes.keeps(&network);
        let is_locked_away = is_kept_here && matches!(screen, Screen::Unlock { .. });
        if is_locked_away {
            return None;
        }
        let left = match is_kept_here {
            true => Left::KeptHere,
            false => Left::of(&session.link),
        };
        Some(Self {
            network,
            end,
            left,
            is_kept_here,
            can_be_seen: was_open || still_answers,
            can_go_on: is_kept_here && still_answers,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::NodeRun;
    use super::*;
    use crate::backend::NetworkEnded;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    const DAY: i64 = 86_400;
    const AT: i64 = 1_798_731_840;

    fn record(by: Option<u64>, name: Option<&str>) -> NetworkRecord {
        NetworkRecord {
            network: "harbor".into(),
            account: Some(7),
            ended: Some(NetworkEnded {
                by,
                name: name.map(str::to_owned),
                at: AT as u64 * 1000,
            }),
            ..NetworkRecord::default()
        }
    }

    fn said(by: Option<u64>, name: Option<&str>, now: i64) -> String {
        let end = End::of(&record(by, name)).unwrap();
        end.says_seen(now, Tongue::ENGLISH).to_string()
    }

    #[test]
    fn it_says_who_ended_the_network_and_the_day_once_that_is_over() {
        assert!(said(Some(9), Some("Nari"), AT).starts_with("Nari ended it today at "));
        assert!(said(Some(9), Some("Nari"), AT + 7 * DAY).starts_with("Nari ended it on "));
        assert!(said(Some(7), Some("Jun"), AT).starts_with("You ended it today at "));
        assert!(said(Some(9), None, AT + 7 * DAY).starts_with("It ended on "));
        assert!(said(None, None, AT).starts_with("It ended today at "));
    }

    #[test]
    fn it_stands_on_the_networks_own_screens_and_says_what_is_left_there() {
        const NODE: &str = "http://127.0.0.1:42";
        let node = crate::backend::RecentEndpoint {
            network: "harbor".into(),
            url: NODE.into(),
            genesis: Some([1; 32]),
            ..Default::default()
        };
        let mut known = KnownState::reached(vec![node]);
        let session = |link| SessionState {
            connected: true,
            connected_rpc: NODE.into(),
            network: "harbor".into(),
            genesis: Some([1; 32]),
            link,
            ..SessionState::default()
        };
        let (answers, unheard) = (session(Link::Connected), session(Link::Unheard));
        let away = |silence| session(Link::Away(silence));
        let (silent, offline) = (away(Silence::Unexplained), away(Silence::Offline));
        let none_here = LocalNodesShown::default();
        let (read, coming) = (ProgramList::Read, ProgramList::Coming);
        let on = |known: &KnownState, screen, session: &SessionState, list, nodes| {
            let over = Over::of(screen, (known, session), list, nodes);
            over.map(|over| (over.left, over.can_be_seen))
        };
        assert_eq!(on(&known, Screen::Desk, &answers, read, &none_here), None);
        known.networks[0].ended = record(Some(9), Some("Nari")).ended;
        assert_eq!(
            on(&known, Screen::Connect, &answers, read, &none_here),
            None
        );
        let locked = Screen::Unlock { awaiting: false };
        for (screen, session, list, says) in [
            (Screen::Desk, &answers, read, (Left::Going, true)),
            (Screen::Desk, &answers, coming, (Left::Going, true)),
            (locked, &answers, coming, (Left::Going, true)),
            (Screen::Desk, &unheard, coming, (Left::Going, false)),
            (Screen::Desk, &offline, read, (Left::Going, true)),
            (Screen::Desk, &silent, read, (Left::Gone, true)),
            (Screen::Desk, &silent, coming, (Left::Gone, false)),
            (locked, &silent, coming, (Left::Gone, false)),
        ] {
            assert_eq!(on(&known, screen, session, list, &none_here), Some(says));
        }
        let its_node = (PathBuf::from("/node"), NodeRun::Stopped);
        let kept_here = LocalNodesShown {
            of_network: BTreeMap::from([(("harbor".to_owned(), 0), its_node)]),
            ..LocalNodesShown::default()
        };
        assert_eq!(
            on(&known, Screen::Desk, &unheard, coming, &kept_here),
            Some((Left::KeptHere, false))
        );
        assert_eq!(on(&known, locked, &unheard, coming, &kept_here), None);
        let goes_on = |session: &SessionState, nodes| {
            let over = Over::of(Screen::Desk, (&known, session), read, nodes);
            over.map(|over| over.can_go_on)
        };
        assert_eq!(goes_on(&answers, &kept_here), Some(true));
        assert_eq!(goes_on(&unheard, &kept_here), Some(false));
        assert_eq!(goes_on(&answers, &none_here), Some(false));
    }

    #[test]
    fn a_network_that_goes_on_has_no_end() {
        assert_eq!(End::of(&NetworkRecord::default()), None);
    }
}
