//! The scenes the shell's screen tests open on: the launcher's layout step
//! and the desk of a connected node, signed in as account 7.
use super::*;

fn booted(screen: Screen, key: bool) -> Seed {
    let mut seed = Seed::boot();
    seed.known = Default::default();
    seed.center = Default::default();
    seed.roster = Default::default();
    seed.screen = screen;
    if key {
        seed.account.key = ducktape_host::backend::KeySeat::Open("ab".into());
        seed.account.account = Some(Some((7, "ada".into())));
    }
    seed
}

pub(super) fn layout_step() -> Seed {
    booted(Screen::Layout, true)
}

pub(super) fn desk() -> Seed {
    let mut seed = booted(Screen::Desk, true);
    seed.session.connected = true;
    seed.session.network = "testkit".into();
    seed.session.connected_rpc = "http://127.0.0.1:1".into();
    seed.known =
        ducktape_host::session::KnownState::reached(vec![crate::backend::RecentEndpoint {
            url: "http://127.0.0.1:1".into(),
            network: "testkit".into(),
            founded: 1,
            ..Default::default()
        }]);
    seed
}

pub(super) const ANOTHER: &str = "http://127.0.0.1:2";

pub(super) fn with_another(mut seed: Seed) -> Seed {
    let mut nodes = seed.known.recent();
    nodes.push(crate::backend::RecentEndpoint {
        url: ANOTHER.into(),
        network: "far".into(),
        founded: 1,
        ..Default::default()
    });
    seed.known = ducktape_host::session::KnownState::reached(nodes);
    seed
}
