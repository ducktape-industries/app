//! What is kept from one drawing to the next, each under a number of its own. A frame's records name
//! what they used by number, so what is drawn as it was is named again with no look at its key.

use gpui_util::collections::FxHashMap;
use slotmap::SlotMap;
use std::{borrow::Borrow, hash::Hash, ops::Range};

slotmap::new_key_type! {
    /// The number one thing is kept under, and none other ever.
    pub(crate) struct Number;
}

struct Kept<K, V> {
    key: K,
    value: V,
    named: usize,
    is_loose: bool,
}

/// Things under numbers. One stays while a record names it, and past that until the next sweep.
pub(crate) struct Numbered<K, V> {
    kept: SlotMap<Number, Kept<K, V>>,
    numbers: FxHashMap<K, Number>,
    /// Those a sweep has to look at: no record named them at some time since the last one.
    loose: Vec<Number>,
}

impl<K, V> Default for Numbered<K, V> {
    fn default() -> Self {
        Self {
            kept: SlotMap::with_key(),
            numbers: FxHashMap::default(),
            loose: Vec::new(),
        }
    }
}

impl<K: Clone + Eq + Hash, V> Numbered<K, V> {
    pub(crate) fn number<Q>(&self, key: &Q) -> Option<Number>
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        self.numbers.get(key).copied()
    }

    pub(crate) fn add(&mut self, key: K, value: V) -> Number {
        let number = self.kept.insert(Kept {
            key: key.clone(),
            value,
            named: 0,
            is_loose: true,
        });
        self.loose.push(number);
        self.numbers.insert(key, number);
        number
    }

    pub(crate) fn key(&self, number: Number) -> Option<&K> {
        self.kept.get(number).map(|kept| &kept.key)
    }

    pub(crate) fn get(&self, number: Number) -> Option<&V> {
        self.kept.get(number).map(|kept| &kept.value)
    }

    pub(crate) fn get_mut(&mut self, number: Number) -> Option<&mut V> {
        self.kept.get_mut(number).map(|kept| &mut kept.value)
    }

    #[cfg(any(test, feature = "bench-support"))]
    pub(crate) fn keys(&self) -> impl Iterator<Item = &K> {
        self.numbers.keys()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn len(&self) -> usize {
        self.kept.len()
    }

    /// Writes `used` at the end of `record`.
    pub(crate) fn record(&mut self, record: &mut Vec<Number>, used: &[Number]) {
        self.name(used);
        record.extend_from_slice(used);
    }

    /// Writes `used` in `record` in the place of what is at `range`.
    pub(crate) fn graft(&mut self, record: &mut Vec<Number>, range: Range<usize>, used: &[Number]) {
        self.name(used);
        for gone in record.splice(range, used.iter().copied()) {
            self.unname(gone);
        }
    }

    /// Leaves the first `len` of `record` and no others.
    pub(crate) fn cut(&mut self, record: &mut Vec<Number>, len: usize) {
        for gone in record.drain(len.min(record.len())..) {
            self.unname(gone);
        }
    }

    /// What no record names, kept until the next sweep.
    pub(crate) fn unnamed(&self) -> Vec<Number> {
        let is_unnamed =
            |number: &Number| self.kept.get(*number).is_some_and(|kept| kept.named == 0);
        self.loose.iter().copied().filter(is_unnamed).collect()
    }

    /// Drops what no record names and nothing else holds.
    pub(crate) fn sweep(&mut self, is_held: impl Fn(&V) -> bool) {
        let (kept, numbers) = (&mut self.kept, &mut self.numbers);
        self.loose.retain(|number| {
            let Some(one) = kept.get_mut(*number) else {
                return false;
            };
            one.is_loose = one.named == 0;
            if !one.is_loose || is_held(&one.value) {
                return one.is_loose;
            }
            if let Some(gone) = kept.remove(*number) {
                numbers.remove(&gone.key);
            }
            false
        });
    }

    fn name(&mut self, used: &[Number]) {
        for number in used {
            if let Some(kept) = self.kept.get_mut(*number) {
                kept.named += 1;
            }
        }
    }

    fn unname(&mut self, number: Number) {
        let Some(kept) = self.kept.get_mut(number) else {
            return;
        };
        kept.named -= 1;
        if kept.named == 0 && !kept.is_loose {
            kept.is_loose = true;
            self.loose.push(number);
        }
    }
}
