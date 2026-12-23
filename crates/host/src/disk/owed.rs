//! What this instance asked to change at one path, in the order asked, from the oldest change the device has not kept. A
//! change asked while an older one stands refused is made over every one since that: what was refused is asked again with
//! it, and nothing older lands over anything newer.

use std::collections::BTreeMap;
use std::sync::Arc;

use noded_client::fs::{Bytes, Change};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stands {
    Asked,
    Refused,
    Kept,
}

#[derive(Default)]
pub(super) struct Owed {
    /// Whether this user alone reads the file.
    pub(super) private: bool,
    asked: u64,
    out: usize,
    changes: BTreeMap<u64, (Change, Stands)>,
}

/// One ask of the device: `change`, which holds this instance's changes numbered `from` to `to`.
pub(super) struct Ask {
    from: u64,
    to: u64,
    pub(super) change: Change,
}

impl Ask {
    pub(super) fn is_one_change(&self) -> bool {
        self.from == self.to
    }
}

impl Owed {
    pub(super) fn asks(&mut self, change: Change) -> Ask {
        self.asked += 1;
        self.changes.insert(self.asked, (change, Stands::Asked));
        self.ask(self.oldest_refused().unwrap_or(self.asked))
    }

    /// What stands refused, to be asked again; none while the device has yet to answer an ask.
    pub(super) fn asks_again(&mut self) -> Option<Ask> {
        let from = self.oldest_refused().filter(|_| self.out == 0)?;
        Some(self.ask(from))
    }

    fn ask(&mut self, from: u64) -> Ask {
        self.out += 1;
        let changes = self.changes.range(from..).map(|(_, (change, _))| change);
        Ask {
            from,
            to: self.asked,
            change: in_order(changes.cloned().collect()),
        }
    }

    pub(super) fn ended(&mut self, ask: &Ask, kept: bool) {
        self.out -= 1;
        if kept {
            let held = self.changes.range_mut(ask.from..=ask.to);
            held.for_each(|(_, (_, stands))| *stands = Stands::Kept);
        } else if let Some((_, stands)) = self.changes.get_mut(&ask.to)
            && *stands == Stands::Asked
        {
            *stands = Stands::Refused;
        }
        while let Some(oldest) = self.changes.first_entry()
            && oldest.get().1 == Stands::Kept
        {
            oldest.remove();
        }
    }

    pub(super) fn refuses(&self) -> bool {
        self.oldest_refused().is_some()
    }

    fn oldest_refused(&self) -> Option<u64> {
        let mut changes = self.changes.iter();
        let refused = changes.find(|(_, (_, stands))| *stands == Stands::Refused);
        refused.map(|(nth, _)| *nth)
    }
}

fn in_order(changes: Vec<Change>) -> Change {
    match <[Change; 1]>::try_from(changes) {
        Ok([change]) => change,
        Err(changes) => Arc::new(move |kept| {
            let mut made: Bytes = kept.map(<[u8]>::to_vec);
            for change in &changes {
                made = change(made.as_deref())?;
            }
            Ok(made)
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn says(word: &'static str) -> Change {
        Arc::new(move |kept| {
            let kept = String::from_utf8(kept.unwrap_or_default().to_vec()).unwrap();
            let others = kept.split_whitespace().filter(|said| *said != word);
            let said: Vec<&str> = others.chain([word]).collect();
            Ok(Some(said.join(" ").into_bytes()))
        })
    }

    fn made(ask: &Ask, kept: &str) -> String {
        let made = (ask.change)(Some(kept.as_bytes())).unwrap().unwrap();
        String::from_utf8(made).unwrap()
    }

    #[test]
    fn a_change_that_lands_keeps_only_what_it_holds() {
        let mut owed = Owed::default();
        let (first, second) = (owed.asks(says("first")), owed.asks(says("second")));
        owed.ended(&first, false);
        owed.ended(&second, true);
        assert!(owed.refuses(), "the first is said to be kept");
        let again = owed.asks_again().unwrap();
        assert_eq!(
            made(&again, "second"),
            "first second",
            "the older lands over the newer"
        );
        owed.ended(&again, true);
        assert!(!owed.refuses());
        assert!(owed.changes.is_empty(), "held after it was kept");
    }

    #[test]
    fn a_change_asked_over_a_refused_one_holds_every_one_since() {
        let mut owed = Owed::default();
        let (first, second) = (owed.asks(says("first")), owed.asks(says("second")));
        owed.ended(&first, false);
        let third = owed.asks(says("third"));
        assert!(!third.is_one_change());
        owed.ended(&second, true);
        assert!(owed.asks_again().is_none(), "asked while an ask is out");
        assert_eq!(made(&third, "second"), "first second third");
        owed.ended(&third, true);
        assert!(!owed.refuses());
        assert!(owed.asks(says("fourth")).is_one_change());
    }

    #[test]
    fn a_change_refused_again_stays_owed() {
        let mut owed = Owed::default();
        let first = owed.asks(says("first"));
        owed.ended(&first, false);
        let again = owed.asks_again().unwrap();
        owed.ended(&again, false);
        let second = owed.asks(says("second"));
        owed.ended(&second, false);
        let again = owed.asks_again().unwrap();
        assert_eq!(made(&again, ""), "first second");
    }
}
