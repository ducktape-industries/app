//! The networks this device knows, one owner for the app: every node reached, most recent first,
//! and the order the networks stand in on the rail, as prefs.json keeps them. Every write of them
//! goes through `Known`, and every list of networks reads it.

use crate::backend;
use gpui_kit::Context;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnownState {
    pub recent_endpoints: Vec<backend::RecentEndpoint>,
    pub network_order: Vec<backend::NetworkPlace>,
}

impl KnownState {
    pub fn load() -> Self {
        Self {
            recent_endpoints: backend::recent_endpoints(),
            network_order: backend::network_order(),
        }
    }
}

pub struct Known {
    state: KnownState,
}

impl Known {
    pub fn load() -> Self {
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

    pub fn move_network(&mut self, node: &str, before: usize, cx: &mut Context<Self>) {
        backend::move_network(node, before);
        self.reread(cx);
    }

    pub fn reread(&mut self, cx: &mut Context<Self>) {
        let next = KnownState::load();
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
