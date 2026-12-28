//! The networks being taken off this computer, read off every Net's `Teardown`: a window ends whichever network its
//! Settings shows, not only the one it is on, so what runs here for a network asks here and no `Teardown` of its own.
use gpui_kit::{App, Context, Entity, WeakEntity};

use super::Teardown;
use crate::backend::NetworkPlace;

#[derive(Default)]
pub struct Endings {
    teardowns: Vec<WeakEntity<Teardown>>,
}

impl Endings {
    /// Reads `teardown` from now on, until its Net is gone.
    pub(super) fn follow(&mut self, teardown: &Entity<Teardown>, cx: &mut Context<Self>) {
        cx.observe(teardown, |_, _, cx| cx.notify()).detach();
        cx.observe_release(teardown, |this, _, cx| {
            this.teardowns.retain(|kept| kept.upgrade().is_some());
            cx.notify();
        })
        .detach();
        self.teardowns.push(teardown.downgrade());
    }

    /// Whether `network` is being taken off this computer, so nothing of it starts here.
    pub fn takes_off(&self, network: &NetworkPlace, cx: &App) -> bool {
        let mut teardowns = self.teardowns.iter().filter_map(WeakEntity::upgrade);
        teardowns.any(|teardown| teardown.read(cx).get().takes_off(network))
    }
}
