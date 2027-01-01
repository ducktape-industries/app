//! How many whole slices of fuel (`view_runner::SLICE`) the calls in flight have used, by the seat each is of. One past
//! its first may never land: the accessibility door waits for no such call, nor does what is typed. A press that waits on
//! one past [`RUNS_ON`] ends its view.

use crate::contract::Watch;
use futures::channel::oneshot;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Where a call runs on rather than works: nine times what the heaviest view seen used for a tick (28, a full canvas), and
/// four to six seconds on an iPhone. It is counted in fuel, so a slow device ends no view that a fast one does not.
pub(in crate::runtime) const RUNS_ON: u64 = 256;

struct Used {
    seat: u64,
    slices: u64,
}

struct Waiting {
    seat: u64,
    past: u64,
    tell: oneshot::Sender<()>,
}

struct Past {
    calls: BTreeMap<u64, Used>,
    waiting: Vec<Waiting>,
}

impl Past {
    fn holds(&self, seat: u64, past: u64) -> bool {
        let mut calls = self.calls.values();
        calls.any(|call| call.seat == seat && call.slices >= past)
    }
}

static PAST: Mutex<Past> = Mutex::new(Past {
    calls: BTreeMap::new(),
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
        if let Some(used) = past.calls.get_mut(&self.id) {
            used.seat = seat;
        }
    }

    pub(in crate::runtime) fn runs_on(&self) -> bool {
        let past = past();
        let used = past.calls.get(&self.id);
        used.is_some_and(|used| used.slices >= RUNS_ON)
    }
}

impl Watch for Call {
    fn past(&self, slices: u64) {
        let told: Vec<oneshot::Sender<()>> = {
            let mut past = past();
            let seat = self.seat.load(Ordering::Relaxed);
            past.calls.insert(self.id, Used { seat, slices });
            let is_told = |waits: &mut Waiting| waits.seat == seat && waits.past <= slices;
            let told = past.waiting.extract_if(.., is_told);
            told.map(|waits| waits.tell).collect()
        };
        for tell in told {
            let _ = tell.send(());
        }
    }

    fn landed(&self) {
        past().calls.remove(&self.id);
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        past().calls.remove(&self.id);
    }
}

pub(super) fn is_past(seat: u64) -> bool {
    past().holds(seat, 1)
}

/// Told when `seat`'s call has used a whole slice; none when it already has.
pub(super) fn told(seat: u64) -> Option<oneshot::Receiver<()>> {
    told_after(seat, 1)
}

pub(super) fn runs_on(seat: u64) -> bool {
    past().holds(seat, RUNS_ON)
}

/// Told when a call of `seat`'s runs on; none when one already does.
pub(super) fn told_as_it_runs_on(seat: u64) -> Option<oneshot::Receiver<()>> {
    told_after(seat, RUNS_ON)
}

fn told_after(seat: u64, slices: u64) -> Option<oneshot::Receiver<()>> {
    let mut past = past();
    if past.holds(seat, slices) {
        return None;
    }
    past.waiting.retain(|waits| !waits.tell.is_canceled());
    let (tell, told) = oneshot::channel();
    past.waiting.push(Waiting {
        seat,
        past: slices,
        tell,
    });
    Some(told)
}
