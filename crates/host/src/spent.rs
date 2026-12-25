//! What each program's views took of this device since the app began, counted whether or not
//! [`crate::perf`] is on: for a shell that keeps a record of its own, as the phone's does.
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

/// What one program's views took, all of them together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spent {
    pub ticks: u64,
    pub ticking: Duration,
    pub fuel: u64,
    pub renders: u64,
}

impl Spent {
    pub fn since(self, before: Self) -> Self {
        Self {
            ticks: self.ticks - before.ticks,
            ticking: self.ticking - before.ticking,
            fuel: self.fuel - before.fuel,
            renders: self.renders - before.renders,
        }
    }
}

static SPENT: Mutex<BTreeMap<&'static str, Spent>> = Mutex::new(BTreeMap::new());

fn spent() -> MutexGuard<'static, BTreeMap<&'static str, Spent>> {
    SPENT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn by_program() -> BTreeMap<&'static str, Spent> {
    spent().clone()
}

pub fn ticked(program: &'static str, took: Duration, fuel: u64) {
    let mut spent = spent();
    let spent = spent.entry(program).or_default();
    spent.ticks += 1;
    spent.ticking += took;
    spent.fuel += fuel;
}

pub(crate) fn rendered(program: &'static str) {
    spent().entry(program).or_default().renders += 1;
}
