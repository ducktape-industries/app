//! The networks this device knows, one owner for the app: every node reached, most recent first,
//! and the order the networks stand in on the rail, as prefs.json keeps them. Every write of them
//! goes through `Known`, and every list of networks reads it; each read reaches the nodes held.

use crate::backend;
use crate::runtime::{Network, pictures::NetworkMark};
use gpui_kit::Context;
use std::collections::BTreeMap;
use std::sync::{Arc, Weak};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnownState {
    pub recent_endpoints: Vec<backend::RecentEndpoint>,
    pub network_order: Vec<backend::NetworkPlace>,
    pub marks: BTreeMap<[u8; 32], NetworkMark>,
}

impl KnownState {
    pub fn load() -> Self {
        Self {
            recent_endpoints: backend::recent_endpoints(),
            network_order: backend::network_order(),
            marks: backend::network_marks()
                .into_iter()
                .map(|(id, digest)| {
                    (
                        id,
                        NetworkMark {
                            digest,
                            network: Weak::new(),
                        },
                    )
                })
                .collect(),
        }
    }
}

pub struct Known {
    state: KnownState,
}

impl Known {
    pub fn load() -> Self {
        tend_reach();
        Self {
            state: KnownState::load(),
        }
    }

    pub fn get(&self) -> &KnownState {
        &self.state
    }

    pub fn note(&mut self, entry: backend::RecentEndpoint, cx: &mut Context<Self>) {
        backend::note_endpoint(entry);
        self.reread(cx);
    }

    pub fn note_signed_in(&mut self, url: &str, signed_in: bool, cx: &mut Context<Self>) {
        backend::note_signed_in(url, signed_in);
        self.reread(cx);
    }

    pub fn forget(&mut self, url: &str, cx: &mut Context<Self>) {
        backend::forget_endpoint(url);
        self.reread(cx);
    }

    /// `node` answered at `url`: what is held to reach another node there is let go.
    #[cfg(feature = "reach")]
    pub(super) fn answered(&mut self, url: &str, node: &[u8], cx: &mut Context<Self>) {
        if backend::drop_another(url, node) {
            self.reread(cx);
        }
    }

    pub fn move_network(&mut self, node: &str, before: usize, cx: &mut Context<Self>) {
        backend::move_network(node, before);
        self.reread(cx);
    }

    pub(super) fn mark(
        &mut self,
        genesis: [u8; 32],
        network: &Arc<Network>,
        picture: Option<[u8; 32]>,
        cx: &mut Context<Self>,
    ) {
        let next = picture.map(|digest| NetworkMark {
            digest,
            network: Arc::downgrade(network),
        });
        let was = self.state.marks.get(&genesis);
        if was == next.as_ref() {
            return;
        }
        if was.map(|mark| mark.digest) != picture {
            backend::note_mark(&genesis, picture);
        }
        match next {
            Some(mark) => {
                self.state.marks.insert(genesis, mark);
            }
            None => {
                self.state.marks.remove(&genesis);
            }
        }
        cx.notify();
    }

    pub fn reread(&mut self, cx: &mut Context<Self>) {
        tend_reach();
        let mut next = KnownState::load();
        for (genesis, mark) in &mut next.marks {
            if let Some(last) = self
                .state
                .marks
                .get(genesis)
                .filter(|last| last.digest == mark.digest)
            {
                mark.network = last.network.clone();
            }
        }
        if next != self.state {
            self.state = next;
            cx.notify();
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn seed(&mut self, state: KnownState, cx: &mut Context<Self>) {
        self.state = state;
        cx.notify();
    }
}

fn tend_reach() {
    #[cfg(feature = "reach")]
    backend::reach::tend(&backend::held_access());
}
