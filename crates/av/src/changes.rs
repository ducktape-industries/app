//! The system's microphones and speakers coming and going, told to whoever waits for one. The
//! system is listened to while anyone does; on Android the app says it ([`devices_changed`]).
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::platform;

type Told = Arc<dyn Fn() + Send + Sync>;

struct Listeners {
    next: u64,
    told: Vec<(u64, Told)>,
    system: Option<platform::Watch>,
}

static LISTENERS: Mutex<Listeners> = Mutex::new(Listeners {
    next: 0,
    told: Vec::new(),
    system: None,
});

fn listeners() -> MutexGuard<'static, Listeners> {
    LISTENERS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A microphone or a speaker came or went, or the system gave one back.
pub fn devices_changed() {
    let told: Vec<Told> = listeners()
        .told
        .iter()
        .map(|(_, told)| told.clone())
        .collect();
    for told in told {
        told();
    }
}

pub(crate) struct Listening(u64);

pub(crate) fn listen(told: impl Fn() + Send + Sync + 'static) -> Listening {
    let mut held = listeners();
    let id = held.next;
    held.next += 1;
    held.told.push((id, Arc::new(told)));
    if held.system.is_none() {
        held.system = Some(platform::watch_devices());
    }
    Listening(id)
}

impl Drop for Listening {
    fn drop(&mut self) {
        let mut held = listeners();
        held.told.retain(|(id, _)| *id != self.0);
        let system = match held.told.is_empty() {
            true => held.system.take(),
            false => None,
        };
        drop(held);
        drop(system);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn a_change_is_told_to_each_that_listens_until_it_lets_go() {
        let (tell, told) = mpsc::channel();
        let again = tell.clone();
        let first = listen(move || {
            let _ = tell.send("first");
        });
        let _second = listen(move || {
            let _ = again.send("second");
        });
        devices_changed();
        assert_eq!(told.try_iter().collect::<Vec<_>>(), ["first", "second"]);
        drop(first);
        devices_changed();
        assert_eq!(told.try_iter().collect::<Vec<_>>(), ["second"]);
    }
}
