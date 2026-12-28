//! What one network's views offer Search: the rows by which its slot's view finds things
//! (`slot.findable`), what its finder found (`slot.found`), whom the person can ask there
//! (`slot.askable`) and the acts of its panes' views (`host.acts`), told to whoever draws them as they
//! move.
use super::Session;
use crate::runtime::acts::{self, Offered};
use crate::runtime::{Network, slot};
use gpui_kit::{Context, Entity, Subscription, Task};
use std::sync::Arc;
use tokio::sync::watch;
use view_wire::methods::{Findable, SlotAskee, SlotFound};

pub struct Offers {
    network: Arc<Network>,
    chain: String,
    _finder: Task<()>,
    _hears: Option<Task<()>>,
    _binds: Subscription,
}

impl Offers {
    pub(super) fn new(
        session: &Entity<Session>,
        network: Arc<Network>,
        cx: &mut Context<Self>,
    ) -> Self {
        let chain = session.read(cx).get().chain.clone();
        Self {
            _finder: notifies(network.finders_to_come(), cx),
            network,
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

    /// None where nobody finds; nothing yet, for no text, while the one that does is on its way.
    pub fn found(&self) -> Option<SlotFound> {
        let is_to_come = *self.network.finders_to_come().borrow() > 0;
        slot::found(&self.chain).or_else(|| is_to_come.then(SlotFound::default))
    }

    /// Whether the network takes a question from the app at all.
    pub fn takes_questions(&self) -> bool {
        slot::errands::takes_questions(&self.chain)
    }

    /// Whom the person can ask, or why that could not be read; none while its notifier has not said.
    pub fn askees(&self) -> Option<Result<Vec<SlotAskee>, String>> {
        slot::errands::askees(&self.chain)
    }

    pub fn acts(&self) -> Vec<Offered> {
        acts::offered(&self.chain)
    }
}

/// Notifies at each move of what the views of `chain` offer, for as long as it is held; nothing to
/// hear before the network has its chain.
fn hears(chain: &str, cx: &mut Context<Offers>) -> Option<Task<()>> {
    (!chain.is_empty()).then(|| notifies(slot::follow_offers(chain), cx))
}

fn notifies<T: 'static>(mut moved: watch::Receiver<T>, cx: &mut Context<Offers>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        while moved.changed().await.is_ok() {
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                return;
            }
        }
    })
}
