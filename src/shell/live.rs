//! Debug builds only: `ducktape-app --live <endpoint> <entry> <seed>`
//! opens one view in a window of its own on the node at `endpoint`, with
//! no launcher, desk or rail around it: a view developer's loop, driven
//! from the programs repository (`cargo run -p <view> --example <view>-live`,
//! which serves a fake node of the real programs and starts this).
//!
//! What the launcher does on a sign-in, done straight: the key seated is
//! `ed25519::from_seed(seed)` (the fake node holds the same key's account),
//! the node is read once for its status, the session and the account are
//! told, and the account is resolved through identity as always. The view
//! is `entry`, the roster entry its program (or its view-only listing) is
//! under. The window the view opens in is the one dialogs open in, so a
//! consent card has a place. The app quits with its last window.

use super::entities::Entities;
use commonware_cryptography::{Signer as _, ed25519};

pub(crate) struct Live {
    endpoint: String,
    program: &'static str,
    seed: u64,
}

impl Live {
    pub(crate) fn parse() -> Live {
        let args: Vec<String> = std::env::args().skip(2).collect();
        let parsed = match args.as_slice() {
            [endpoint, name, seed] if program::is_name(name) => {
                seed.parse().ok().map(|seed| Live {
                    endpoint: endpoint.trim_end_matches('/').to_owned(),
                    program: crate::runtime::intern(name),
                    seed,
                })
            }
            _ => None,
        };
        parsed.unwrap_or_else(|| {
            eprintln!("usage: ducktape-app --live <http://host:port> <program-id> <seed>");
            std::process::exit(2)
        })
    }
}

pub(crate) fn boot(live: Live, entities: &Entities, cx: &mut gpui_kit::App) {
    let runtime = rt::task::handle();
    let client = crate::backend::rpc_client(live.endpoint.clone());
    let status = match runtime.block_on(client.status()) {
        Ok(status) => status,
        Err(error) => {
            eprintln!("{}: {error}", live.endpoint);
            std::process::exit(1);
        }
    };
    let chain = crate::runtime::chain_named(&status.network, &status.genesis);
    let seat = (entities.account.read(cx).seat().seats()).of(&chain, &status.network);
    let key = ed25519::PrivateKey::from_seed(live.seed);
    runtime.block_on(seat.seat_key(std::sync::Arc::new(key)));
    let verified = crate::backend::load_verification(&chain, &live.endpoint);
    if let Err(other) = entities.net.network.connected(&client, &seat, verified) {
        eprintln!(
            "{}: the node is of {}, not {}",
            live.endpoint, other.reached, other.bound
        );
        std::process::exit(1);
    }
    entities.session.update(cx, |session, cx| {
        session.live(live.endpoint.clone(), &status, chain, cx)
    });
    entities
        .account
        .update(cx, |account, cx| account.live(client, seat, cx));
    entities
        .windows
        .update(cx, |windows, cx| windows.open_live(live.program, cx));
    cx.on_window_closed(|cx, _| {
        cx.defer(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        });
    })
    .detach();
}
