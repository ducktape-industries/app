//! One device's sync, IO left to its host: a setting changed here becomes a sealed message for
//! every other member, a message taken from the inbox is opened and merged, and a device joins by
//! showing a code that a member approves.

use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::card::{Card, DeviceId, DeviceKeys};
use crate::envelope::{Message, Refused, Unsealable, open, seal};
use crate::state::{Merged, State};

const CODE_PREFIX: &str = "ducktape-sync:";

/// One sealed message and the members it goes to, each by its own card's relay and inbox; a
/// welcome is the one message a device joins by, which no later message stands in for.
#[derive(Debug, PartialEq)]
pub struct Sending {
    pub to: Vec<Card>,
    pub sealed: Vec<u8>,
    pub welcome: bool,
}

/// What a message taken from the inbox did here.
#[derive(Debug, PartialEq)]
pub enum Took {
    /// It opened and merged; what moved.
    Merged(Merged),
    /// It was set aside, for this reason.
    SetAside(Refused),
}

/// What a device asking to be added shows as its code: its card, and the token the welcome it
/// takes must carry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Asking {
    pub card: Card,
    pub token: String,
}

impl Asking {
    pub fn to_code(&self) -> String {
        let json = serde_json::to_vec(self).expect("an asking serializes");
        format!("{CODE_PREFIX}{}", hex::encode(json))
    }

    pub fn from_code(code: &str) -> Option<Asking> {
        let hex_digits = code.trim().strip_prefix(CODE_PREFIX)?;
        let json = hex::decode(hex_digits).ok()?;
        serde_json::from_slice(&json).ok()
    }
}

pub struct Device {
    keys: DeviceKeys,
    state: State,
    asking: Option<Asking>,
}

impl Device {
    pub fn new(keys: DeviceKeys, state: State) -> Device {
        Device {
            keys,
            state,
            asking: None,
        }
    }

    pub fn still_asking(mut self, asking: Option<Asking>) -> Device {
        let me = self.keys.device();
        self.asking = asking.filter(|asking| asking.card.device == me);
        self
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn keys(&self) -> &DeviceKeys {
        &self.keys
    }

    pub fn asking(&self) -> Option<&Asking> {
        self.asking.as_ref()
    }

    pub fn others(&self) -> Vec<Card> {
        let me = self.keys.device();
        let cards = self.state.members.cards().into_iter();
        cards.filter(|card| card.device != me).collect()
    }

    pub fn whole_state(&self) -> Result<Option<Sending>, Unsealable> {
        let to = self.others();
        if to.is_empty() {
            return Ok(None);
        }
        let sealed = seal(&self.keys, &to, &Message::State(self.state.clone()))?;
        Ok(Some(Sending {
            to,
            sealed,
            welcome: false,
        }))
    }

    pub fn noted(&mut self, key: &str, value: Value) -> Result<Option<Sending>, Unsealable> {
        let me = self.keys.device();
        if !self.state.set(&me, key, value) {
            return Ok(None);
        }
        self.whole_state()
    }

    pub fn stop_asking(&mut self) {
        self.asking = None;
    }

    pub fn ask(&mut self, name: &str, relay: &str) -> Asking {
        let mut token = [0u8; 16];
        OsRng.fill_bytes(&mut token);
        let asking = Asking {
            card: self.keys.card(name, relay),
            token: hex::encode(token),
        };
        self.asking = Some(asking.clone());
        asking
    }

    pub fn approve(&mut self, asking: Asking) -> Result<Vec<Sending>, Unsealable> {
        let me = self.keys.device();
        let joining = asking.card.device.clone();
        self.state.set_card(&me, asking.card.clone());
        let welcome = Message::Welcome {
            token: asking.token,
            state: self.state.clone(),
        };
        let welcome = seal(&self.keys, std::slice::from_ref(&asking.card), &welcome)?;
        let mut sending = vec![Sending {
            to: vec![asking.card],
            sealed: welcome,
            welcome: true,
        }];
        let told: Vec<Card> = self
            .others()
            .into_iter()
            .filter(|card| card.device != joining)
            .collect();
        if !told.is_empty() {
            let sealed = seal(&self.keys, &told, &Message::State(self.state.clone()))?;
            sending.push(Sending {
                to: told,
                sealed,
                welcome: false,
            });
        }
        Ok(sending)
    }

    pub fn remove(&mut self, device: &DeviceId) -> Result<Option<Sending>, Unsealable> {
        let me = self.keys.device();
        if !self.state.remove_card(&me, device) {
            return Ok(None);
        }
        self.whole_state()
    }

    pub fn move_to(&mut self, name: &str, relay: &str) -> Result<Option<Sending>, Unsealable> {
        let me = self.keys.device();
        if !self.state.set_card(&me, self.keys.card(name, relay)) {
            return Ok(None);
        }
        self.whole_state()
    }

    fn welcomed(&mut self, from: &DeviceId, token: &str, state: State) -> Took {
        let is_asked = self
            .asking
            .as_ref()
            .is_some_and(|asking| asking.token == token);
        if !is_asked {
            return Took::SetAside(Refused::NotAsked);
        }
        if !state.members.has(from) {
            return Took::SetAside(Refused::NotAMember);
        }
        self.asking = None;
        let settings = state
            .settings
            .iter()
            .map(|(key, stamped)| (key.clone(), stamped.value.clone()))
            .collect();
        let clock = self.state.clock.max(state.clock);
        self.state = State { clock, ..state };
        Took::Merged(Merged {
            settings,
            members: true,
        })
    }

    pub fn took(&mut self, sealed: &[u8]) -> Took {
        match open(&self.keys, sealed) {
            Err(refused) => Took::SetAside(refused),
            Ok((from, Message::Welcome { token, state })) => self.welcomed(&from, &token, state),
            Ok((from, Message::State(incoming))) => {
                if !self.state.members.has(&from) {
                    return Took::SetAside(Refused::NotAMember);
                }
                Took::Merged(self.state.merge(incoming))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn alone(name: &str, relay: &str) -> Device {
        let keys = DeviceKeys::generate();
        let card = keys.card(name, relay);
        Device::new(keys, State::founded(card))
    }

    fn paired() -> (Device, Device) {
        let mut mac = alone("Mac", "https://relay-a");
        let mut phone = alone("Phone", "https://relay-b");
        let asking = phone.ask("Phone", "https://relay-b");
        let sending = mac
            .approve(Asking::from_code(&asking.to_code()).unwrap())
            .unwrap();
        phone.took(&sending[0].sealed);
        (mac, phone)
    }

    #[test]
    fn a_code_reads_back_as_the_asking_it_shows_and_nothing_else_reads_as_one() {
        let mut phone = alone("Phone", "https://relay");
        let asking = phone.ask("Phone", "https://relay");
        assert_eq!(
            Asking::from_code(&format!("  {}\n", asking.to_code())),
            Some(asking.clone())
        );
        assert_eq!(phone.asking(), Some(&asking));
        assert_eq!(Asking::from_code("ducktape-sync:zz"), None);
        assert_eq!(
            Asking::from_code(&asking.to_code().replace("ducktape-sync:", "")),
            None
        );
    }

    #[test]
    fn an_approved_device_takes_the_members_state_as_its_own() {
        let mut mac = alone("Mac", "https://relay-a");
        mac.noted("appearance", json!("dark")).unwrap();
        let mut phone = alone("Phone", "https://relay-b");
        phone.noted("appearance", json!("light")).unwrap();
        phone.noted("motion", json!(false)).unwrap();
        let asking = phone.ask("Phone", "https://relay-b");

        let sending = mac.approve(asking.clone()).unwrap();
        assert_eq!(sending.len(), 1, "no one else to tell");
        assert_eq!(sending[0].to, vec![asking.card]);
        assert!(sending[0].welcome);
        let took = phone.took(&sending[0].sealed);
        assert_eq!(
            took,
            Took::Merged(Merged {
                settings: vec![("appearance".to_string(), json!("dark"))],
                members: true
            })
        );
        assert_eq!(phone.state().settings, mac.state().settings);
        assert_eq!(phone.state().members, mac.state().members);
        assert_eq!(phone.asking(), None);
    }

    #[test]
    fn a_welcome_without_the_token_shown_or_once_taken_is_set_aside() {
        let mut mac = alone("Mac", "https://relay-a");
        let mut phone = alone("Phone", "https://relay-b");
        let mut asking = phone.ask("Phone", "https://relay-b");
        let real = asking.token.clone();
        asking.token = "00".repeat(16);
        let forged = mac.approve(asking.clone()).unwrap();
        assert_eq!(
            phone.took(&forged[0].sealed),
            Took::SetAside(Refused::NotAsked)
        );
        asking.token = real;
        let welcome = mac.approve(asking).unwrap();
        assert!(matches!(phone.took(&welcome[0].sealed), Took::Merged(_)));
        assert_eq!(
            phone.took(&welcome[0].sealed),
            Took::SetAside(Refused::NotAsked)
        );
    }

    #[test]
    fn an_asking_carried_over_takes_its_welcome_and_another_devices_does_not_carry() {
        let mut mac = alone("Mac", "https://relay-a");
        let keys = DeviceKeys::generate();
        let card = keys.card("Phone", "https://relay-b");
        let mut phone = Device::new(keys, State::founded(card));
        let asking = phone.ask("Phone", "https://relay-b");
        let welcome = mac.approve(asking.clone()).unwrap();

        let Device { keys, state, .. } = phone;
        let mut restarted = Device::new(keys, state).still_asking(Some(asking.clone()));
        assert_eq!(restarted.asking(), Some(&asking));
        assert!(matches!(
            restarted.took(&welcome[0].sealed),
            Took::Merged(_)
        ));
        let other = alone("Pad", "https://relay-c").still_asking(Some(asking));
        assert_eq!(other.asking(), None);
    }

    #[test]
    fn approving_a_third_device_tells_the_members_already_there() {
        let (mut mac, mut phone) = paired();
        let mut pad = alone("Pad", "https://relay-c");
        let asking = pad.ask("Pad", "https://relay-c");
        let sending = mac.approve(asking).unwrap();
        assert_eq!(sending.len(), 2);
        assert!(!sending[1].welcome);
        assert_eq!(
            sending[1]
                .to
                .iter()
                .map(|card| card.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Phone"]
        );
        assert!(matches!(pad.took(&sending[0].sealed), Took::Merged(_)));
        assert!(matches!(
            phone.took(&sending[1].sealed),
            Took::Merged(Merged { members: true, .. })
        ));
        assert_eq!(phone.state().members.cards().len(), 3);

        let from_pad = pad.noted("text_size", json!(18)).unwrap().unwrap();
        assert_eq!(from_pad.to.len(), 2);
        assert!(matches!(phone.took(&from_pad.sealed), Took::Merged(_)));
        assert_eq!(phone.state().settings["text_size"].value, json!(18));
    }

    #[test]
    fn a_member_holding_an_older_list_keeps_a_device_approved_since() {
        let (mut mac, mut phone) = paired();
        for size in 0..10 {
            phone.noted("text_size", json!(size)).unwrap();
        }
        let mut pad = alone("Pad", "https://relay-c");
        mac.approve(pad.ask("Pad", "https://relay-c")).unwrap();
        let from_phone = phone.noted("motion", json!(false)).unwrap().unwrap();
        assert!(matches!(mac.took(&from_phone.sealed), Took::Merged(_)));
        assert!(mac.state().members.has(&pad.keys().device()));
        assert_eq!(mac.others().len(), 2);
    }

    #[test]
    fn a_setting_changed_on_one_device_arrives_on_the_other_and_its_echo_sends_nothing() {
        let (mut mac, mut phone) = paired();
        let sending = mac.noted("appearance", json!("dark")).unwrap().unwrap();
        assert_eq!(sending.to.len(), 1);
        assert_eq!(sending.to[0].relay, "https://relay-b");
        let took = phone.took(&sending.sealed);
        assert_eq!(
            took,
            Took::Merged(Merged {
                settings: vec![("appearance".to_string(), json!("dark"))],
                members: false
            })
        );
        assert_eq!(phone.state(), mac.state());
        assert_eq!(phone.noted("appearance", json!("dark")), Ok(None));
    }

    #[test]
    fn a_removed_device_is_no_longer_sent_to_and_what_it_sends_is_set_aside() {
        let (mut mac, mut phone) = paired();
        let gone = mac.remove(&phone.keys().device()).unwrap();
        assert_eq!(gone, None, "no one left to tell");
        assert_eq!(mac.noted("motion", json!(true)), Ok(None));
        let from_removed = phone.noted("motion", json!(false)).unwrap().unwrap();
        assert_eq!(
            mac.took(&from_removed.sealed),
            Took::SetAside(Refused::NotAMember)
        );
    }

    #[test]
    fn a_device_that_moves_its_inbox_tells_the_others_where_and_a_move_to_the_same_says_nothing() {
        let (mut mac, mut phone) = paired();
        let clock = phone.state().clock;
        assert_eq!(phone.move_to("Phone", "https://relay-b"), Ok(None));
        assert_eq!(phone.state().clock, clock);
        let moved = phone
            .move_to("Phone", "https://elsewhere")
            .unwrap()
            .unwrap();
        assert!(matches!(
            mac.took(&moved.sealed),
            Took::Merged(Merged { members: true, .. })
        ));
        let to_phone = mac.noted("look", json!({})).unwrap().unwrap();
        assert_eq!(to_phone.to[0].relay, "https://elsewhere");
    }

    #[test]
    fn a_device_with_no_one_else_sends_nothing() {
        let mut mac = alone("Mac", "https://relay");
        assert_eq!(mac.noted("appearance", json!("light")), Ok(None));
        assert_eq!(mac.state().settings["appearance"].value, json!("light"));
    }

    #[test]
    fn a_state_from_outside_the_members_is_set_aside_and_moves_nothing() {
        let (mac, mut phone) = paired();
        let outsider = DeviceKeys::generate();
        let phone_card = mac.others().remove(0);
        let sealed = seal(
            &outsider,
            &[phone_card],
            &Message::State(mac.state().clone()),
        )
        .unwrap();
        let before = phone.state().clone();
        assert_eq!(phone.took(&sealed), Took::SetAside(Refused::NotAMember));
        assert_eq!(phone.state(), &before);
    }
}
