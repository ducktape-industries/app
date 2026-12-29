//! What keeps the key screen waiting while it is the network and not this device: read by the screen that says it, and
//! by the notices, which then don't say it over again.
use ducktape_host::backend::{KeySeat, Unopened};
use ducktape_host::locale::Phrase;
use ducktape_host::session::{Down, Link};
use noded_client::identity::Missed;

/// What the key screen waits for that this device has no part in.
#[derive(Debug, PartialEq)]
pub(crate) enum Waited {
    /// The network's node on this computer, which is down.
    OwnNode(Down),
    /// The network, which does not answer.
    Network(Link),
    /// The network, which nothing leads to, and why.
    Unled(Phrase),
    /// The node, which answered this instead of the key the account holds.
    Unsaid(Phrase),
}

pub(crate) fn waited(key: &KeySeat, link: &Link, account_awaited: bool) -> Option<Waited> {
    let node_owes_the_key = matches!(key, KeySeat::Failed(Unopened::Node(_)));
    let on_the_node = account_awaited || node_owes_the_key;
    match (link, key) {
        (Link::Down(down), _) if on_the_node => Some(Waited::OwnNode(down.clone())),
        (
            Link::Connected | Link::Unheard,
            KeySeat::Failed(Unopened::Node(Missed::Otherwise(why))),
        ) => Some(Waited::Unsaid(why.clone())),
        (Link::Connected | Link::Unheard, _) => None,
        (Link::Disconnected(why), _) if account_awaited => Some(Waited::Unled(why.clone())),
        (away, _) if node_owes_the_key => Some(Waited::Network(away.clone())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ducktape_host::session::Silence;

    fn unanswered() -> KeySeat {
        let why = Phrase::as_is("error sending request");
        KeySeat::Failed(Unopened::Node(Missed::Unanswered(why)))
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
        let key = KeySeat::Open("00".to_owned());
        let down = Link::Down(Down::Stopped);
        let own_node = Some(Waited::OwnNode(Down::Stopped));
        assert_eq!(waited(&key, &down, true), own_node);
        assert_eq!(waited(&key, &down, false), None);
        assert_eq!(waited(&key, &Link::Away(Silence::Unexplained), true), None);
    }

    #[test]
    fn an_account_awaited_of_a_network_nothing_leads_to_says_why() {
        let key = KeySeat::Open("00".to_owned());
        let why = Phrase::as_is("its computer is asleep");
        let unled = Link::Disconnected(why.clone());
        assert_eq!(waited(&key, &unled, true), Some(Waited::Unled(why)));
        assert_eq!(waited(&key, &unled, false), None);
    }

    #[test]
    fn a_key_this_device_keeps_is_the_devices_to_open_whatever_the_node_does() {
        let why = Phrase::as_is("the keychain said no");
        let key = KeySeat::Failed(Unopened::Device(why));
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
        let key = KeySeat::Failed(Unopened::Node(Missed::Otherwise(why.clone())));
        let unsaid = Some(Waited::Unsaid(why));
        assert_eq!(waited(&key, &Link::Connected, false), unsaid);
        let away = Some(Waited::Network(Link::Away(Silence::Offline)));
        assert_eq!(waited(&key, &Link::Away(Silence::Offline), false), away);
    }
}
