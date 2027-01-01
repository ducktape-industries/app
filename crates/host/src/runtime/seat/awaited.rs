use super::{LOADING, Network, lock, what_waits_goes_on};
use std::sync::Arc;

/// Held by a pane somebody waits for, from its code being here until it has come
/// ([`Seat::has_come`](super::entity::Seat::has_come)). Meanwhile nothing loads for no pane: all views of a phone share
/// one page and a few cores, and each that is made there ahead of its opening slows the one that is opened.
pub(super) struct Awaited(Arc<Network>);

impl Awaited {
    pub(super) fn on(network: &Arc<Network>) -> Self {
        lock(&LOADING).awaited.push(network.clone());
        Self(network.clone())
    }

    #[cfg(test)]
    pub(super) fn is_held_on(network: &Arc<Network>) -> bool {
        (lock(&LOADING).awaited.iter()).any(|on| Arc::ptr_eq(on, network))
    }
}

impl Drop for Awaited {
    fn drop(&mut self) {
        let mut loaders = lock(&LOADING);
        let held = (loaders.awaited.iter()).position(|on| Arc::ptr_eq(on, &self.0));
        if let Some(held) = held {
            loaders.awaited.swap_remove(held);
        }
        what_waits_goes_on(loaders);
    }
}
