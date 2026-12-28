//! What one network's views offer Search: the rows by which its slot's view finds things
//! (`slot.findable`), what its finder found (`slot.found`) and the acts of its panes' views
//! (`host.acts`), told to whoever draws them as they move.
use super::Session;
use crate::runtime::acts::{self, Offered};
use crate::runtime::slot;
use gpui_kit::{Context, Entity, Subscription, Task};
use view_wire::methods::{Findable, SlotFound};

pub struct Offers {
    chain: String,
    _hears: Option<Task<()>>,
    _binds: Subscription,
}

impl Offers {
    pub(super) fn new(session: &Entity<Session>, cx: &mut Context<Self>) -> Self {
        let chain = session.read(cx).get().chain.clone();
        Self {
            _hears: hears(&chain, cx),
            _binds: cx.observe(session, |this, session, cx| {
                let chain = &session.read(cx).get().chain;
                if this.chain != *chain {
                    this.chain = chain.clone();
                    this._hears = hears(&this.chain, cx);
                    cx.notify();
                }
            }),
            chain,
        }
    }

    pub fn findable(&self) -> Vec<Findable> {
        slot::findable(&self.chain)
    }

    pub fn found(&self) -> Option<SlotFound> {
        slot::found(&self.chain)
    }

    pub fn acts(&self) -> Vec<Offered> {
        acts::offered(&self.chain)
    }
}

/// Notifies at each move of what the views of `chain` offer, for as long as it is held; nothing to
/// hear before the network has its chain.
fn hears(chain: &str, cx: &mut Context<Offers>) -> Option<Task<()>> {
    if chain.is_empty() {
        return None;
    }
    let mut moved = slot::follow_offers(chain);
    Some(cx.spawn(async move |this, cx| {
        while moved.changed().await.is_ok() {
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                return;
            }
        }
    }))
}
