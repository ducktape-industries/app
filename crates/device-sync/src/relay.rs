//! The relay's HTTP contract as a device speaks it, the same contract the sync-relay crate of the
//! services repository serves: put a message in a device's inbox, take the oldest of one's own.

use crate::card::{Card, DeviceKeys};

pub const MESSAGE_HEADER: &str = "message";

fn root(relay: &str) -> &str {
    relay.trim_end_matches('/')
}

pub fn put_url(to: &Card) -> String {
    format!("{}/v1/boxes/{}", root(&to.relay), to.inbox)
}

pub fn take_url(relay: &str, acknowledged: Option<&str>) -> String {
    match acknowledged {
        Some(id) => format!("{}/v1/inbox?ack={id}", root(relay)),
        None => format!("{}/v1/inbox", root(relay)),
    }
}

pub fn authorization(keys: &DeviceKeys) -> String {
    format!("Bearer {}", keys.inbox_secret_hex())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_puts_in_the_inbox_its_card_names_on_the_relay_its_card_names() {
        let keys = DeviceKeys::generate();
        let card = keys.card("Phone", "https://sync.example/");
        assert_eq!(
            put_url(&card),
            format!("https://sync.example/v1/boxes/{}", card.inbox)
        );
    }

    #[test]
    fn a_take_acknowledges_the_message_taken_before_it() {
        assert_eq!(
            take_url("https://sync.example", None),
            "https://sync.example/v1/inbox"
        );
        assert_eq!(
            take_url("https://sync.example/", Some("ab")),
            "https://sync.example/v1/inbox?ack=ab"
        );
        let keys = DeviceKeys::generate();
        assert_eq!(
            authorization(&keys),
            format!("Bearer {}", keys.inbox_secret_hex())
        );
    }
}
