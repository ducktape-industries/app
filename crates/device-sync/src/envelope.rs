//! The envelope a device's message travels in: signed by its sender, then age-encrypted to every
//! device it is for, so a relay sees ciphertext only and a receiver knows which device wrote it.

use std::io::Write;

use serde::{Deserialize, Serialize};

use crate::card::{Card, DeviceId, DeviceKeys};
use crate::state::State;

/// What one device tells another.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Message {
    /// The sender's whole state, for a member to merge.
    State(State),
    /// The state a device asking to be added takes as its own, with the token its code showed.
    Welcome { token: String, state: State },
}

#[derive(Serialize, Deserialize)]
struct Signed {
    from: DeviceId,
    message: String,
    signature: String,
}

/// Why a device could not seal a message.
#[derive(Debug, PartialEq, Eq)]
pub enum Unsealable {
    /// The message is for no device.
    NoRecipients,
    /// A card names no age recipient that parses.
    BadRecipient(String),
}

/// Why a device sets aside a message it took.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// It is not encrypted to this device.
    NotForThisDevice,
    /// It opened, but holds no signed message.
    Malformed,
    /// Its signature is not its signer's over what it holds.
    BadSignature,
    /// Its signer is no device this one syncs with.
    NotAMember,
    /// A welcome whose token is not the one this device's code shows.
    NotAsked,
}

pub fn seal(keys: &DeviceKeys, to: &[Card], message: &Message) -> Result<Vec<u8>, Unsealable> {
    let recipients = to
        .iter()
        .map(|card| {
            let parsed = card.recipient.parse::<age::x25519::Recipient>();
            parsed.map_err(|_| Unsealable::BadRecipient(card.recipient.clone()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let encryptor = age::Encryptor::with_recipients(
        recipients
            .iter()
            .map(|recipient| recipient as &dyn age::Recipient),
    )
    .map_err(|_| Unsealable::NoRecipients)?;
    let message = serde_json::to_string(message).expect("a message serializes");
    let signed = Signed {
        from: keys.device(),
        signature: hex::encode(keys.sign(message.as_bytes())),
        message,
    };
    let plaintext = serde_json::to_vec(&signed).expect("a signed message serializes");
    let mut sealed = Vec::new();
    let mut writer = encryptor
        .wrap_output(&mut sealed)
        .expect("a Vec takes every write");
    writer
        .write_all(&plaintext)
        .expect("a Vec takes every write");
    writer.finish().expect("a Vec takes every write");
    Ok(sealed)
}

pub fn open(keys: &DeviceKeys, sealed: &[u8]) -> Result<(DeviceId, Message), Refused> {
    let plaintext = age::decrypt(keys.identity(), sealed).map_err(|_| Refused::NotForThisDevice)?;
    let signed: Signed = serde_json::from_slice(&plaintext).map_err(|_| Refused::Malformed)?;
    let signature = hex::decode(&signed.signature).map_err(|_| Refused::Malformed)?;
    if !signed.from.verifies(signed.message.as_bytes(), &signature) {
        return Err(Refused::BadSignature);
    }
    let message = serde_json::from_str(&signed.message).map_err(|_| Refused::Malformed)?;
    Ok((signed.from, message))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state_of(keys: &DeviceKeys, name: &str) -> State {
        let mut state = State::founded(keys.card(name, "https://relay"));
        state.set(&keys.device(), "appearance", serde_json::json!("dark"));
        state
    }

    #[test]
    fn every_device_sealed_to_opens_the_message_and_knows_its_sender() {
        let (mac, phone) = (DeviceKeys::generate(), DeviceKeys::generate());
        let members = [
            mac.card("Mac", "https://relay"),
            phone.card("Phone", "https://relay"),
        ];
        let message = Message::State(state_of(&mac, "Mac"));
        let sealed = seal(&mac, &members, &message).unwrap();
        assert_eq!(open(&phone, &sealed), Ok((mac.device(), message.clone())));
        assert_eq!(open(&mac, &sealed), Ok((mac.device(), message)));
    }

    #[test]
    fn a_device_not_sealed_to_cannot_open_it() {
        let (mac, phone, outsider) = (
            DeviceKeys::generate(),
            DeviceKeys::generate(),
            DeviceKeys::generate(),
        );
        let members = [
            mac.card("Mac", "https://relay"),
            phone.card("Phone", "https://relay"),
        ];
        let sealed = seal(&mac, &members, &Message::State(state_of(&mac, "Mac"))).unwrap();
        assert_eq!(open(&outsider, &sealed), Err(Refused::NotForThisDevice));
        assert_eq!(open(&phone, b"not age"), Err(Refused::NotForThisDevice));
    }

    #[test]
    fn a_message_whose_signature_is_not_its_senders_is_set_aside() {
        let (mac, phone, forger) = (
            DeviceKeys::generate(),
            DeviceKeys::generate(),
            DeviceKeys::generate(),
        );
        let message = serde_json::to_string(&Message::State(state_of(&forger, "Mac"))).unwrap();
        let forged = Signed {
            from: mac.device(),
            signature: hex::encode(forger.sign(message.as_bytes())),
            message,
        };
        let recipient = phone
            .card("Phone", "https://relay")
            .recipient
            .parse::<age::x25519::Recipient>()
            .unwrap();
        let sealed = age::encrypt(&recipient, &serde_json::to_vec(&forged).unwrap()).unwrap();
        assert_eq!(open(&phone, &sealed), Err(Refused::BadSignature));
    }

    #[test]
    fn a_card_without_an_age_recipient_or_no_card_at_all_seals_nothing() {
        let mac = DeviceKeys::generate();
        let mut broken = mac.card("Mac", "https://relay");
        broken.recipient = "age1nothing".to_string();
        let message = Message::State(state_of(&mac, "Mac"));
        assert_eq!(
            seal(&mac, &[broken], &message),
            Err(Unsealable::BadRecipient("age1nothing".to_string()))
        );
        assert_eq!(seal(&mac, &[], &message), Err(Unsealable::NoRecipients));
    }
}
