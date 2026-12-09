//! What a tab holds of its secrets: IndexedDB's values as its in-order queue last wrote or read them, and the tab's own
//! sets not landed yet, which get answers first; a set leaves the pending ones once it lands or fails, unless a later
//! set of its name is pending.

use std::collections::HashMap;

#[derive(Default)]
pub struct Held {
    landed: HashMap<String, Vec<u8>>,
    pending: HashMap<String, Pending>,
    sets: u64,
}

struct Pending {
    set: u64,
    value: Option<Vec<u8>>,
}

impl Held {
    pub fn loaded(landed: HashMap<String, Vec<u8>>) -> Self {
        Self {
            landed,
            ..Self::default()
        }
    }

    pub fn get(&self, name: &str) -> Option<Vec<u8>> {
        match self.pending.get(name) {
            Some(pending) => pending.value.clone(),
            None => self.landed.get(name).cloned(),
        }
    }

    pub fn set(&mut self, name: &str, value: Option<Vec<u8>>) -> u64 {
        self.sets += 1;
        let set = self.sets;
        self.pending.insert(name.to_owned(), Pending { set, value });
        set
    }

    pub fn read(&mut self, name: &str, value: Option<Vec<u8>>) {
        match value {
            Some(value) => self.landed.insert(name.to_owned(), value),
            None => self.landed.remove(name),
        };
    }

    pub fn landed(&mut self, name: &str, set: u64, value: Option<Vec<u8>>) {
        self.read(name, value);
        self.done(name, set);
    }

    pub fn done(&mut self, name: &str, set: u64) {
        let newest = self
            .pending
            .get(name)
            .is_some_and(|pending| pending.set == set);
        if newest {
            self.pending.remove(name);
        }
    }
}

#[cfg(test)]
mod tests;
