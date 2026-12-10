//! The state devices keep alike: each following setting and each member's card, every one with
//! the stamp of the write that set it, merged by the later stamp so every device ends alike.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::card::{Card, DeviceId};

/// When a write happened: a Lamport clock, a tie broken by the device that wrote.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Stamp {
    pub clock: u64,
    pub writer: DeviceId,
}

/// A setting's value with the stamp of the write that set it; null is no value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stamped {
    pub stamp: Stamp,
    pub value: Value,
}

/// One device's place among the members with the stamp of the write that set it: its card, or
/// none once it was removed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Member {
    pub stamp: Stamp,
    pub card: Option<Card>,
}

/// Every device ever written into the members, by its device id.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct Members(BTreeMap<String, Member>);

impl Members {
    pub fn cards(&self) -> Vec<Card> {
        self.0
            .values()
            .filter_map(|member| member.card.clone())
            .collect()
    }

    pub fn card(&self, device: &DeviceId) -> Option<&Card> {
        self.0.get(&device.0)?.card.as_ref()
    }

    pub fn has(&self, device: &DeviceId) -> bool {
        self.card(device).is_some()
    }
}

/// One device's state: the highest clock it has seen, its settings and its members.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub clock: u64,
    pub settings: BTreeMap<String, Stamped>,
    pub members: Members,
}

/// What a merge moved on this device: the settings whose value changed, and whether any
/// member's card did.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Merged {
    pub settings: Vec<(String, Value)>,
    pub members: bool,
}

impl State {
    pub fn founded(card: Card) -> State {
        let stamp = Stamp {
            clock: 0,
            writer: card.device.clone(),
        };
        let mut members = Members::default();
        members.0.insert(
            card.device.0.clone(),
            Member {
                stamp,
                card: Some(card),
            },
        );
        State {
            clock: 0,
            settings: BTreeMap::new(),
            members,
        }
    }

    fn next_stamp(&mut self, writer: &DeviceId) -> Stamp {
        self.clock += 1;
        Stamp {
            clock: self.clock,
            writer: writer.clone(),
        }
    }

    pub fn set(&mut self, writer: &DeviceId, key: &str, value: Value) -> bool {
        let unchanged = self
            .settings
            .get(key)
            .is_some_and(|held| held.value == value);
        if unchanged {
            return false;
        }
        let stamp = self.next_stamp(writer);
        self.settings
            .insert(key.to_string(), Stamped { stamp, value });
        true
    }

    pub fn set_card(&mut self, writer: &DeviceId, card: Card) -> bool {
        if self.members.card(&card.device) == Some(&card) {
            return false;
        }
        let stamp = self.next_stamp(writer);
        let member = Member {
            stamp,
            card: Some(card.clone()),
        };
        self.members.0.insert(card.device.0, member);
        true
    }

    pub fn remove_card(&mut self, writer: &DeviceId, device: &DeviceId) -> bool {
        if !self.members.has(device) {
            return false;
        }
        let stamp = self.next_stamp(writer);
        let member = Member { stamp, card: None };
        self.members.0.insert(device.0.clone(), member);
        true
    }

    pub fn merge(&mut self, incoming: State) -> Merged {
        self.clock = self.clock.max(incoming.clock);
        let mut merged = Merged::default();
        for (key, theirs) in incoming.settings {
            let ours = self.settings.get(&key);
            let theirs_is_later = ours.is_none_or(|ours| theirs.stamp > ours.stamp);
            if !theirs_is_later {
                continue;
            }
            let value_moves = ours.is_none_or(|ours| ours.value != theirs.value);
            if value_moves {
                merged.settings.push((key.clone(), theirs.value.clone()));
            }
            self.settings.insert(key, theirs);
        }
        for (device, theirs) in incoming.members.0 {
            let ours = self.members.0.get(&device);
            let theirs_is_later = ours.is_none_or(|ours| theirs.stamp > ours.stamp);
            if !theirs_is_later {
                continue;
            }
            let ours_card = ours.and_then(|ours| ours.card.as_ref());
            merged.members |= ours_card != theirs.card.as_ref();
            self.members.0.insert(device, theirs);
        }
        merged
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::card::DeviceKeys;

    fn device() -> (DeviceKeys, Card) {
        let keys = DeviceKeys::generate();
        let card = keys.card("device", "https://relay");
        (keys, card)
    }

    #[test]
    fn a_setting_written_later_wins_wherever_it_was_written() {
        let ((_, mac), (_, phone)) = (device(), device());
        let mut on_mac = State::founded(mac.clone());
        on_mac.set(&mac.device, "appearance", json!("dark"));
        let mut on_phone = on_mac.clone();
        on_phone.set(&phone.device, "appearance", json!("light"));

        let merged = on_mac.merge(on_phone.clone());
        assert_eq!(
            merged.settings,
            vec![("appearance".to_string(), json!("light"))]
        );
        assert_eq!(on_mac.merge(on_phone.clone()), Merged::default());
        assert_eq!(on_phone.merge(on_mac.clone()), Merged::default());
        assert_eq!(on_mac, on_phone);
    }

    #[test]
    fn a_write_after_a_merge_is_later_than_everything_merged() {
        let ((_, mac), (_, phone)) = (device(), device());
        let mut on_phone = State::founded(phone.clone());
        for clock in 0..5 {
            on_phone.set(&phone.device, "text_size", json!(clock));
        }
        let mut on_mac = State::founded(mac.clone());
        on_mac.merge(on_phone.clone());
        on_mac.set(&mac.device, "text_size", json!(20));
        assert_eq!(
            on_phone.merge(on_mac).settings,
            vec![("text_size".to_string(), json!(20))]
        );
    }

    #[test]
    fn writes_on_one_clock_are_ordered_by_their_device() {
        let ((_, mac), (_, phone)) = (device(), device());
        let mut on_mac = State::founded(mac.clone());
        let mut on_phone = State::founded(mac.clone());
        on_mac.set(&mac.device, "motion", json!(false));
        on_phone.set(&phone.device, "motion", json!(true));
        let mut mac_after = on_mac.clone();
        mac_after.merge(on_phone.clone());
        on_phone.merge(on_mac);
        assert_eq!(mac_after.settings, on_phone.settings);
    }

    #[test]
    fn setting_the_value_held_writes_nothing() {
        let (_, mac) = device();
        let mut state = State::founded(mac.clone());
        assert!(state.set(&mac.device, "look", json!({"accent": "blue"})));
        assert!(!state.set(&mac.device, "look", json!({"accent": "blue"})));
        assert!(!state.set_card(&mac.device, mac.clone()));
        assert_eq!(state.clock, 1);
    }

    #[test]
    fn each_card_merges_on_its_own_stamp_so_a_stale_list_drops_and_revives_no_one() {
        let ((_, mac), (_, phone), (_, pad)) = (device(), device(), device());
        let mut on_mac = State::founded(mac.clone());
        on_mac.set_card(&mac.device, phone.clone());
        let mut on_phone = on_mac.clone();
        for size in 0..10 {
            on_phone.set(&phone.device, "text_size", json!(size));
        }
        on_mac.set_card(&mac.device, pad.clone());

        assert!(!on_mac.merge(on_phone.clone()).members);
        assert!(on_mac.members.has(&pad.device), "a stale list dropped pad");
        on_mac.remove_card(&mac.device, &pad.device);
        let mut stale = on_phone.clone();
        stale.merge(State {
            members: {
                let mut with_pad = Members::default();
                with_pad.0.insert(
                    pad.device.0.clone(),
                    Member {
                        stamp: Stamp {
                            clock: 1,
                            writer: mac.device.clone(),
                        },
                        card: Some(pad.clone()),
                    },
                );
                with_pad
            },
            ..State::founded(mac.clone())
        });
        on_mac.merge(stale);
        assert!(!on_mac.members.has(&pad.device), "a stale list revived pad");

        on_phone.merge(on_mac.clone());
        assert_eq!(on_phone.members.cards(), on_mac.members.cards());
    }

    #[test]
    fn a_device_behind_on_the_clock_still_moves_its_own_card() {
        let ((_, mac), (_, phone)) = (device(), device());
        let mut on_mac = State::founded(mac.clone());
        on_mac.set_card(&mac.device, phone.clone());
        let mut on_phone = on_mac.clone();
        for size in 0..10 {
            on_mac.set(&mac.device, "text_size", json!(size));
        }
        let moved = Card {
            relay: "https://elsewhere".to_string(),
            ..phone.clone()
        };
        on_phone.set_card(&phone.device, moved.clone());
        assert!(on_mac.merge(on_phone).members);
        assert_eq!(on_mac.members.card(&phone.device), Some(&moved));
    }
}
