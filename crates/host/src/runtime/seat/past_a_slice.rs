//! Which seats have a call in flight that has used a whole slice of fuel (`view_runner::SLICE`), which a call never may.
//! The accessibility door waits for no such call, nor does what is typed: it may never land.

use crate::contract::Watch;
use futures::channel::oneshot;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

#[derive(Default)]
struct Past {
    seats: BTreeMap<u64, u64>,
    waiting: Vec<(u64, oneshot::Sender<()>)>,
}

impl Past {
    fn holds(&self, seat: u64) -> bool {
        self.seats.values().any(|past| *past == seat)
    }
}

static PAST: Mutex<Past> = Mutex::new(Past {
    seats: BTreeMap::new(),
    waiting: Vec::new(),
});

fn past() -> MutexGuard<'static, Past> {
    PAST.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The call a view has in flight, and the seat the view is in.
pub(in crate::runtime) struct Call {
    id: u64,
    seat: AtomicU64,
}

impl Call {
    pub(in crate::runtime) fn of(seat: u64) -> Arc<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Arc::new(Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            seat: AtomicU64::new(seat),
        })
    }

    pub(in crate::runtime) fn placed_in(&self, seat: u64) {
        let mut past = past();
        self.seat.store(seat, Ordering::Relaxed);
        let goes_on = past.seats.contains_key(&self.id);
        if goes_on {
            past.seats.insert(self.id, seat);
        }
    }
}

impl Watch for Call {
    fn past_a_slice(&self) {
        let told: Vec<oneshot::Sender<()>> = {
            let mut past = past();
            let seat = self.seat.load(Ordering::Relaxed);
            past.seats.insert(self.id, seat);
            let mine = past.waiting.extract_if(.., |(of, _)| *of == seat);
            mine.map(|(_, tell)| tell).collect()
        };
        for tell in told {
            let _ = tell.send(());
        }
    }

    fn landed(&self) {
        past().seats.remove(&self.id);
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        past().seats.remove(&self.id);
    }
}

pub(super) fn is_past(seat: u64) -> bool {
    past().holds(seat)
}

/// Told when `seat`'s call has used a whole slice; none when it already has.
pub(super) fn told(seat: u64) -> Option<oneshot::Receiver<()>> {
    let mut past = past();
    if past.holds(seat) {
        return None;
    }
    past.waiting.retain(|(_, tell)| !tell.is_canceled());
    let (tell, told) = oneshot::channel();
    past.waiting.push((seat, tell));
    Some(told)
}
