//! The landed-later gate's runner (SPEC §13.3): a [`ViewRunner`] that runs
//! view code on the wasmtime runner and lands each answer on the seat's
//! [`Landing`] when the test says: at once (the in-place order), on a
//! later [`Pump::release_next`] / [`Pump::release_all`] (the next
//! `cx.defer`, or late), or never. What a JSC page does across its
//! process boundary, on Linux, before any simulator sees it. A page that
//! dies ([`Pump::die`]) stays dead: every call into its instance from then
//! on lands the runner's fault, as the contract's dead-page rules say.
//! While the test says calls loop ([`Pump::looping`]), a held answer is a call that never returns:
//! it ends as one does on a real runner, at its instance's `stop` or drop.

use super::WasmtimeRunner;
use crate::contract::{
    Entries, Fault, Landed, Landing, Preparation, SeatId, ViewInstance, ViewRunner,
};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

type Dead = Arc<AtomicBool>;

fn death() -> Landed {
    Landed::Fault(Fault::Runner("the page died".into()))
}

/// The answers held back, and whether the next ones are held.
#[derive(Clone, Default)]
pub struct Pump(Arc<Mutex<Held>>);

#[derive(Default)]
struct Held {
    holding: bool,
    dying: bool,
    looping: bool,
    answers: VecDeque<(Landing, Landed, Option<Dead>)>,
    ticked: Vec<Vec<u8>>,
}

impl Pump {
    fn lock(&self) -> std::sync::MutexGuard<'_, Held> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// From now on every answer waits for a release.
    pub fn hold(&self) {
        self.lock().holding = true;
    }

    /// From now on every answer lands at once; what is held stays held.
    pub fn at_once(&self) {
        self.lock().holding = false;
    }

    /// What the held answers are, oldest first: `Landed`'s variant names.
    pub fn held_kinds(&self) -> Vec<String> {
        self.lock()
            .answers
            .iter()
            .map(|(_, landed, _)| {
                let shown = format!("{landed:?}");
                shown.split('(').next().unwrap_or_default().to_owned()
            })
            .collect()
    }

    /// The events each tick was begun with since the last read, oldest first.
    pub fn ticked(&self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.lock().ticked)
    }

    /// How many answers wait.
    pub fn held(&self) -> usize {
        self.lock().answers.len()
    }

    /// Lands the oldest held answer; whether there was one.
    pub fn release_next(&self) -> bool {
        let next = self.lock().answers.pop_front();
        next.map(|(land, landed, _)| land.send(landed)).is_some()
    }

    /// Lands every held answer, oldest first; how many.
    pub fn release_all(&self) -> usize {
        let mut released = 0;
        while self.release_next() {
            released += 1;
        }
        released
    }

    /// The page the held answers came from dies (SPEC §6.5): each lands as
    /// the runner's fault instead, the instances they came from stay dead
    /// (every later call into one lands the runner's fault too), and
    /// answers land at once from now on.
    pub fn die(&self) -> usize {
        let answers = {
            let mut held = self.lock();
            held.holding = false;
            std::mem::take(&mut held.answers)
        };
        let died = answers.len();
        for (land, _, dead) in answers {
            if let Some(dead) = dead {
                dead.store(true, Ordering::Relaxed);
            }
            land.send(death());
        }
        died
    }

    /// While `dying`, the page is dead: every answer from then on lands at
    /// once as the runner's fault, as a call into a page that already died
    /// does; then a new page answers again.
    pub fn dying(&self, dying: bool) {
        self.lock().dying = dying;
    }

    /// Every held answer's call has used `slices` whole slices of fuel and goes on.
    pub fn past(&self, slices: u64) {
        let held: Vec<_> = (self.lock().answers.iter())
            .map(|(land, _, _)| land.clone())
            .collect();
        for land in held {
            land.past(slices);
        }
    }

    /// While `looping`, every held answer stands for a call that never returns.
    pub fn looping(&self, looping: bool) {
        self.lock().looping = looping;
    }

    fn end(&self, dead: &Dead) {
        let ended = {
            let mut held = self.lock();
            if !held.looping {
                return;
            }
            let answers = std::mem::take(&mut held.answers);
            let (ended, others) = answers
                .into_iter()
                .partition(|(_, _, of)| of.as_ref().is_some_and(|of| Arc::ptr_eq(of, dead)));
            held.answers = others;
            ended
        };
        let ended: VecDeque<(Landing, Landed, Option<Dead>)> = ended;
        for (land, _, _) in ended {
            dead.store(true, Ordering::Relaxed);
            land.send(death());
        }
    }

    /// Lands `landed`, from the instance whose page `dead` is (none for a
    /// seating), as the test says.
    fn land(&self, land: &Landing, landed: Landed, dead: Option<&Dead>) {
        let mut held = self.lock();
        if held.dying {
            drop(held);
            land.send(death());
            return;
        }
        match held.holding {
            true => held
                .answers
                .push_back((land.clone(), landed, dead.cloned())),
            false => {
                drop(held);
                land.send(landed);
            }
        }
    }
}

/// The wasmtime runner, its answers routed through a [`Pump`].
pub struct DeferredRunner {
    inner: WasmtimeRunner,
    /// The test's handle on what lands when.
    pub pump: Pump,
}

impl Default for DeferredRunner {
    /// Answers at once until the pump is told to hold.
    fn default() -> Self {
        Self {
            inner: WasmtimeRunner::new(crate::contract::RunnerConfig {
                cache_dir: None,
                compile_apart: None,
            }),
            pump: Pump::default(),
        }
    }
}

impl ViewRunner for DeferredRunner {
    fn prepare<'a>(
        &'a self,
        hash: [u8; 32],
        code: crate::contract::Code<'a>,
        view_bytes: usize,
        preparation: Preparation,
    ) -> rt::Fut<'a, Result<crate::contract::Prepared, crate::contract::Failure>> {
        ViewRunner::prepare(&self.inner, hash, code, view_bytes, preparation)
    }

    fn holds_again(&self) -> bool {
        self.inner.holds_again()
    }

    fn held(
        &self,
        hash: [u8; 32],
        view_bytes: usize,
    ) -> Option<std::sync::Arc<dyn std::any::Any + Send + Sync>> {
        self.inner.held(hash, view_bytes)
    }

    fn instantiate(&self, hash: [u8; 32], seat: SeatId, entries: Entries, land: Landing) {
        let (inner_land, inner) = Landing::channel();
        self.inner.instantiate(hash, seat, entries, inner_land);
        let landed = match inner.try_recv() {
            Ok(Landed::Seated(instance)) => Landed::Seated(Box::new(DeferredInstance {
                inner: instance,
                answers: inner,
                land: land.clone(),
                pump: self.pump.clone(),
                dead: Dead::default(),
            })),
            Ok(other) => other,
            Err(_) => unreachable!("the wasmtime runner lands at once"),
        };
        self.pump.land(&land, landed, None);
    }

    fn describer(
        &self,
        hash: [u8; 32],
        module: crate::contract::Code<'_>,
    ) -> rt::Fut<'static, Result<Arc<dyn crate::contract::Describer>, crate::contract::Unanswered>>
    {
        if self.pump.lock().dying {
            let died = crate::contract::Unanswered::Runner("the page died".into());
            return Box::pin(std::future::ready(Err(died)));
        }
        self.inner.describer(hash, module)
    }

    fn module(
        &self,
        hash: [u8; 32],
        module: crate::contract::Code<'_>,
    ) -> rt::Fut<
        'static,
        Result<std::sync::Arc<dyn crate::contract::KeptModule>, crate::contract::Unanswered>,
    > {
        self.inner.module(hash, module)
    }
}

struct DeferredInstance {
    inner: Box<dyn ViewInstance>,
    answers: async_channel::Receiver<Landed>,
    land: Landing,
    pump: Pump,
    dead: Dead,
}

impl DeferredInstance {
    fn call(&mut self, call: impl FnOnce(&mut dyn ViewInstance)) {
        if self.dead.load(Ordering::Relaxed) {
            self.pump.land(&self.land, death(), Some(&self.dead));
            return;
        }
        call(&mut *self.inner);
        while let Ok(landed) = self.answers.try_recv() {
            self.pump.land(&self.land, landed, Some(&self.dead));
        }
    }
}

impl Drop for DeferredInstance {
    fn drop(&mut self) {
        self.stop();
    }
}

impl ViewInstance for DeferredInstance {
    fn debug_dump(&self) -> String {
        self.inner.debug_dump()
    }

    fn trace(&self) -> Option<crate::contract::trace::Trace> {
        self.inner.trace()
    }

    fn code_hash(&self) -> [u8; 32] {
        self.inner.code_hash()
    }

    fn begin_init(&mut self) {
        self.call(|inner| inner.begin_init());
    }

    fn begin_tick(&mut self, events: Vec<u8>) {
        self.pump.lock().ticked.push(events.clone());
        self.call(|inner| inner.begin_tick(events));
    }

    fn begin_snapshot(&mut self) {
        self.call(|inner| inner.begin_snapshot());
    }

    fn begin_restore(&mut self, snapshot: Vec<u8>) {
        self.call(|inner| inner.begin_restore(snapshot));
    }

    fn fuel_used(&self) -> u64 {
        self.inner.fuel_used()
    }

    fn memory_bytes(&self) -> usize {
        self.inner.memory_bytes()
    }

    fn stop(&mut self) {
        self.pump.end(&self.dead);
    }

    #[cfg(test)]
    fn memory_for_test(&self) -> &[u8] {
        self.inner.memory_for_test()
    }

    #[cfg(test)]
    fn memory_mut_for_test(&mut self) -> &mut [u8] {
        self.inner.memory_mut_for_test()
    }
}
