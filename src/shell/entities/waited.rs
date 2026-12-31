//! What keeps the key screen waiting while it is the network and not this device: read by the screen that says it, and
//! by the notices, which then don't say it over again.
use ducktape_host::backend::{KeySeat, Unopened};
use ducktape_host::locale::Phrase;
use ducktape_host::session::{AccountState, Down, Link};

/// What the key screen waits for that this device has no part in.
#[derive(Debug, PartialEq)]
pub(crate) enum Waited {
    /// The network's node on this computer, which is down.
    OwnNode(Down),
    /// The network, which does not answer.
    Network(Link),
    /// The node, which answered this instead of the key the account holds, or of the account that key is on.
    Unsaid(Phrase),
}

pub(crate) fn waited(account: &AccountState, link: &Link, account_awaited: bool) -> Option<Waited> {
    let node_owes_the_key = matches!(account.key, KeySeat::Failed(Unopened::Node(_)));
    let on_the_node = account_awaited || node_owes_the_key;
    match link {
        Link::Down(down) if on_the_node => Some(Waited::OwnNode(down.clone())),
        Link::Connected | Link::Unheard => {
            let why = account.unsaid()?;
            Some(Waited::Unsaid(why.clone()))
        }
        Link::Disconnected(_) | Link::Unled(_) if account_awaited => {
            Some(Waited::Network(link.clone()))
        }
        away if node_owes_the_key => Some(Waited::Network(away.clone())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ducktape_host::session::{Silence, Unanswered};
    use noded_client::identity::Missed;

    fn at(key: KeySeat) -> AccountState {
        AccountState {
            key,
            ..AccountState::default()
        }
    }

    fn unanswered() -> AccountState {
        let why = Phrase::as_is("error sending request");
        at(KeySeat::Failed(Unopened::Node(Missed::Unanswered(why))))
    }

    #[test]
    fn a_key_that_waits_for_the_node_says_how_the_network_is_away_and_never_the_key() {
        let stopped = || Link::Down(Down::Stopped);
        let key = unanswered();
        let own_node = Some(Waited::OwnNode(Down::Stopped));
        assert_eq!(waited(&key, &stopped(), false), own_node);
        let away = Some(Waited::Network(Link::Away(Silence::Unexplained)));
        assert_eq!(waited(&key, &Link::Away(Silence::Unexplained), false), away);
        assert_eq!(waited(&key, &Link::Connected, false), None);
    }

    #[test]
    fn a_key_in_hand_waits_only_for_the_node_that_is_to_name_its_account() {
        let key = at(KeySeat::Open("00".to_owned()));
        let down = Link::Down(Down::Stopped);
        let own_node = Some(Waited::OwnNode(Down::Stopped));
        assert_eq!(waited(&key, &down, true), own_node);
        assert_eq!(waited(&key, &down, false), None);
        assert_eq!(waited(&key, &Link::Away(Silence::Unexplained), true), None);
    }

    #[test]
    fn an_account_awaited_of_a_network_nothing_leads_to_says_why() {
        let key = at(KeySeat::Open("00".to_owned()));
        let why = Phrase::as_is("its computer is asleep");
        let unled = Link::Unled(why);
        let said = Some(Waited::Network(unled.clone()));
        assert_eq!(waited(&key, &unled, true), said);
        assert_eq!(waited(&key, &unled, false), None);
    }

    #[test]
    fn a_key_this_device_keeps_is_the_devices_to_open_whatever_the_node_does() {
        let why = Phrase::as_is("the keychain said no");
        let key = at(KeySeat::Failed(Unopened::Device(why)));
        for link in [
            Link::Connected,
            Link::Away(Silence::Unexplained),
            Link::Down(Down::Stopped),
        ] {
            assert_eq!(waited(&key, &link, false), None, "{link:?}");
        }
    }

    #[test]
    fn a_node_that_answered_without_the_key_is_told_in_its_own_words() {
        let why = Phrase::as_is("identity runs no such query");
        let key = at(KeySeat::Failed(Unopened::Node(Missed::Otherwise(
            why.clone(),
        ))));
        let unsaid = Some(Waited::Unsaid(why));
        assert_eq!(waited(&key, &Link::Connected, false), unsaid);
        let away = Some(Waited::Network(Link::Away(Silence::Offline)));
        assert_eq!(waited(&key, &Link::Away(Silence::Offline), false), away);
    }

    #[test]
    fn a_node_that_answered_without_the_keys_account_is_told_in_its_own_words_and_a_cut_ask_is_not()
    {
        let missed = |missed| AccountState {
            unanswered: Some(Unanswered::Failed(missed)),
            ..at(KeySeat::Open("00".to_owned()))
        };
        let why = Phrase::as_is("account 7 is suspended");
        let refused = missed(Missed::Otherwise(why.clone()));
        let unsaid = Some(Waited::Unsaid(why.clone()));
        assert_eq!(waited(&refused, &Link::Connected, true), unsaid);
        let cut = missed(Missed::Unanswered(why));
        assert_eq!(waited(&cut, &Link::Connected, true), None);
    }
}
