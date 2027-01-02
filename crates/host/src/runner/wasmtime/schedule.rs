//! The one Wasmtime compiler slot, in request order within each priority.

use super::lock;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use tokio::sync::watch;

#[derive(Default)]
pub(super) struct Queue {
    turns: Mutex<Turns>,
    changed: watch::Sender<()>,
}

#[derive(Default)]
struct Turns {
    occupied: bool,
    waiting: VecDeque<Arc<Job>>,
}

#[derive(Default)]
pub(super) struct Job {
    required: AtomicUsize,
}

impl Job {
    pub(super) fn needed(&self) -> bool {
        self.required.load(Relaxed) != 0
    }
}

impl Queue {
    pub(super) async fn turn(self: &Arc<Self>, job: &Arc<Job>) -> Turn {
        let _place = Waiting { queue: self, job };
        lock(&self.turns).waiting.push_back(job.clone());
        self.changed.send_replace(());
        let mut changed = self.changed.subscribe();
        loop {
            if let Some(turn) = self.take(job) {
                return turn;
            }
            let _ = changed.changed().await;
        }
    }

    fn take(self: &Arc<Self>, job: &Arc<Job>) -> Option<Turn> {
        let mut turns = lock(&self.turns);
        if turns.occupied {
            return None;
        }
        let waiting = &mut turns.waiting;
        let first = waiting.iter().position(|job| job.needed()).unwrap_or(0);
        let next = waiting.get(first)?;
        if !Arc::ptr_eq(next, job) {
            return None;
        }
        waiting.remove(first);
        turns.occupied = true;
        Some(Turn(self.clone()))
    }

    pub(super) fn should_yield(&self, job: &Job) -> bool {
        let turns = lock(&self.turns);
        !job.needed() && turns.waiting.iter().any(|job| job.needed())
    }

    pub(super) async fn requested(&self, job: &Job) {
        let mut changed = self.changed.subscribe();
        while !self.should_yield(job) {
            let _ = changed.changed().await;
        }
    }
}

struct Waiting<'a> {
    queue: &'a Queue,
    job: &'a Arc<Job>,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        let mut turns = lock(&self.queue.turns);
        let had = turns.waiting.len();
        turns.waiting.retain(|job| !Arc::ptr_eq(job, self.job));
        if turns.waiting.len() != had {
            self.queue.changed.send_replace(());
        }
    }
}

pub(crate) struct Turn(Arc<Queue>);

impl Drop for Turn {
    fn drop(&mut self) {
        lock(&self.0.turns).occupied = false;
        self.0.changed.send_replace(());
    }
}

pub(super) struct Claim {
    queue: Arc<Queue>,
    job: Arc<Job>,
    needed: bool,
}

impl Claim {
    pub(super) fn new(queue: Arc<Queue>, job: Arc<Job>, needed: bool) -> Self {
        let mut claim = Self {
            queue,
            job,
            needed: false,
        };
        claim.set(needed);
        claim
    }

    pub(super) fn set(&mut self, needed: bool) {
        if self.needed == needed {
            return;
        }
        self.needed = needed;
        let _turns = lock(&self.queue.turns);
        let required = &self.job.required;
        let priority_changed = match needed {
            true => required.fetch_add(1, Relaxed) == 0,
            false => required.fetch_sub(1, Relaxed) == 1,
        };
        if priority_changed {
            self.queue.changed.send_replace(());
        }
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.set(false);
    }
}

#[cfg(test)]
mod tests;
