//! A seat on its way: whoever draws it sent its view to a place, and nothing of the view is drawn
//! until it got there. How far that is depends on who sent it ([`Until`]).
use crate::runtime::{Destination, Intent, View};
use std::collections::BTreeSet;
use view_wire::methods::Navigation;

/// Where a seat sent to a place has got there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Until {
    /// Its view heard where to go. It draws the rest of the way itself, with its own signs of reading.
    #[default]
    ItHeardWhere,
    /// Its view stands there. A view keeps what it showed up until it has read the next, so a screen
    /// that comes in with it would bring the place it left, and then move once more.
    ItStandsThere,
}

#[derive(Default)]
pub(super) struct Way {
    until: Until,
    /// What its view waited for already as it was sent: that is no part of the way.
    asked_before: BTreeSet<u64>,
    /// The place Back returns it to, which it names by [`Navigation::Replace`]. A route has no name
    /// before its view gives it one, by [`Navigation::Visit`].
    returns_to: Option<Vec<u8>>,
    /// Its view named the place it was sent to.
    is_named: bool,
}

impl Way {
    pub(super) fn to_go(until: Until, view: Option<&View>) -> Self {
        Self {
            until,
            asked_before: view.map(View::awaits).unwrap_or_default(),
            returns_to: None,
            is_named: false,
        }
    }

    pub(super) fn is_until(&self, until: Until) -> bool {
        self.until == until
    }

    /// Another view was seated here on the way, whose requests are its own.
    pub(super) fn starts_over(&mut self) {
        self.asked_before.clear();
        self.is_named = false;
    }

    pub(super) fn is_sent(&mut self, to: &Destination) {
        self.returns_to = match to {
            Destination::Route(_) => None,
            Destination::Return(place, _) => Some(place.clone()),
        };
        self.is_named = false;
    }

    /// Whether `view`, which has heard where to go, is not there yet as it asks for `intents`: it has
    /// not named the place, and still reads it. Some places are never named: the one it stands at
    /// already, one that is gone or refused, and an act. Nor is it there while it rests, whatever it
    /// says: a view goes on out of sight and draws nothing of it, so what stands is the place it left
    /// until it is told that it is drawn and draws again.
    pub(super) fn goes_on(&mut self, view: &View, intents: &[Intent]) -> bool {
        let names_it = |intent: &Intent| match intent {
            Intent::Navigate(Navigation::Visit(_)) => true,
            Intent::Navigate(Navigation::Replace(place)) => self.returns_to.as_ref() == Some(place),
            _ => false,
        };
        self.is_named |= intents.iter().any(names_it);
        let is_there = self.is_named || !view.reads_where_it_goes(&self.asked_before);
        self.is_until(Until::ItStandsThere) && !(view.drawn && is_there)
    }
}

#[cfg(test)]
mod tests;
