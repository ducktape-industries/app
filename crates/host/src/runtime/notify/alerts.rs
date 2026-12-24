//! The alerts filed here, each until the node that wakes the reader's other devices was told they
//! saw it.

use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Where an alert stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Alert {
    /// In this row, which nobody read yet.
    Unread(u64),
    /// Seen by its person, and still to be told.
    Seen,
}

/// Each alert by the number of its change.
#[derive(Default)]
pub(super) struct Alerts {
    every: BTreeMap<u64, Alert>,
    unread_in: HashMap<u64, BTreeSet<u64>>,
    seen: BTreeSet<u64>,
    changed: BTreeSet<u64>,
}

impl Alerts {
    pub(super) fn put(&mut self, change: u64, alert: Option<Alert>) {
        let was = match alert {
            Some(alert) => self.every.insert(change, alert),
            None => self.every.remove(&change),
        };
        if was == alert {
            return;
        }
        match was {
            Some(Alert::Unread(row)) => {
                let left = self.unread_in.get_mut(&row).is_some_and(|changes| {
                    changes.remove(&change);
                    changes.is_empty()
                });
                if left {
                    self.unread_in.remove(&row);
                }
            }
            Some(Alert::Seen) => {
                self.seen.remove(&change);
            }
            None => {}
        }
        match alert {
            Some(Alert::Unread(row)) => {
                self.unread_in.entry(row).or_default().insert(change);
            }
            Some(Alert::Seen) => {
                self.seen.insert(change);
            }
            None => {}
        }
        self.changed.insert(change);
    }

    pub(super) fn saw(&mut self, row: u64) {
        self.leave(row, Some(Alert::Seen));
    }

    pub(super) fn forget(&mut self, row: u64) {
        self.leave(row, None);
    }

    fn leave(&mut self, row: u64, to: Option<Alert>) {
        for change in self.unread_in.get(&row).cloned().unwrap_or_default() {
            self.put(change, to);
        }
    }

    pub(super) fn seen(&self) -> impl Iterator<Item = u64> + '_ {
        self.seen.iter().copied()
    }

    pub(super) fn rows(&self) -> Vec<u64> {
        self.unread_in.keys().copied().collect()
    }

    pub(super) fn len(&self) -> usize {
        self.every.len()
    }

    pub(super) fn all(&self) -> impl Iterator<Item = (u64, Option<Alert>)> + '_ {
        self.every
            .iter()
            .map(|(change, alert)| (*change, Some(*alert)))
    }

    pub(super) fn take_changed(&mut self) -> Vec<(u64, Option<Alert>)> {
        let changed = std::mem::take(&mut self.changed);
        (changed.into_iter())
            .map(|change| (change, self.every.get(&change).copied()))
            .collect()
    }
}
