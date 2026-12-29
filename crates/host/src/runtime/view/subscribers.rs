//! Who subscribed to each piece of the host's shared state a view reads. Each value's owner
//! compares it and publishes a move; the table forwards it to every subscriber and keeps no
//! value. A value handed once goes to the first subscriber alone.
use super::*;
use view_wire::methods::Haptic;

/// A piece of the host's shared state a view subscribes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Topic {
    Key,
    Session,
    Visible,
    Placement,
    OverAll,
    Before,
    Debug,
    Felt(Haptic),
    Route,
    Return,
    Framing,
    Items,
    Spotlight,
    SpotlightAsk,
}

/// Each topic's subscription ids, in the order they asked.
#[derive(Debug, Default)]
pub struct Subscribers(std::collections::BTreeMap<Topic, Vec<u64>>);

impl Subscribers {
    pub fn add(&mut self, topic: Topic, id: u64) {
        self.0.entry(topic).or_default().push(id);
    }

    pub fn cancel(&mut self, id: u64) {
        self.0.retain(|_, ids| {
            ids.retain(|subscriber| *subscriber != id);
            !ids.is_empty()
        });
    }

    pub fn of(&self, topic: Topic) -> &[u64] {
        self.0.get(&topic).map(Vec::as_slice).unwrap_or_default()
    }

    pub fn first(&self, topic: Topic) -> Option<u64> {
        self.of(topic).first().copied()
    }

    pub fn felt(&self) -> impl Iterator<Item = Haptic> {
        self.0.keys().filter_map(|topic| match topic {
            Topic::Felt(haptic) => Some(*haptic),
            _ => None,
        })
    }
}

impl View {
    pub(crate) fn subscribe(&mut self, topic: Topic, id: u64, current: Option<Vec<u8>>) {
        self.subscribers.add(topic, id);
        if let Some(current) = current {
            self.stream_item(id, current);
        }
    }

    pub(crate) fn publish(&mut self, topic: Topic, value: Vec<u8>) {
        for id in self.subscribers.of(topic).to_vec() {
            self.stream_item(id, value.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cancel_ends_only_its_own_subscription_and_the_next_comes_first() {
        let mut subscribers = Subscribers::default();
        subscribers.add(Topic::Route, 1);
        subscribers.add(Topic::Route, 2);
        subscribers.add(Topic::Visible, 3);
        assert_eq!(subscribers.first(Topic::Route), Some(1));
        subscribers.cancel(1);
        assert_eq!(subscribers.of(Topic::Route), [2]);
        assert_eq!(subscribers.first(Topic::Route), Some(2));
        assert_eq!(subscribers.of(Topic::Visible), [3]);
        subscribers.cancel(2);
        assert_eq!(subscribers.first(Topic::Route), None);
        assert!(subscribers.of(Topic::Debug).is_empty());
    }
}
