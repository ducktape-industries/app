//! How the app says that a view's network is away (`host.network_away`), for any view of that network.

use super::node::spawn_host_subscription;
use super::*;
use methods::NetworkAway;

pub(super) fn follow(view: &mut View, id: u64, payload: &[u8]) -> bool {
    if let Err(error) = wire::decode_asked::<()>(payload) {
        view.refuse(id, refusal::MALFORMED_REQUEST, error);
        return true;
    }
    let network = view.connection.on.get();
    let Some(mut away) = network.map(|network| network.away.subscribe()) else {
        view.refuse(id, refusal::NOT_CONNECTED, "not connected to a workspace");
        return true;
    };
    let mut languages = crate::locale::follow();
    spawn_host_subscription(view, id, move |mut items| async move {
        let mut told = None;
        loop {
            let tongue = Tongue::among(languages.borrow_and_update().iter());
            let says = away.borrow_and_update().clone();
            let now = says.map(|says| {
                let (title, note) = says(tongue);
                NetworkAway {
                    title: title.into(),
                    note: note.into(),
                }
            });
            if told.as_ref() != Some(&now) {
                if !items.send(Ok(wire::encode(&now))).await {
                    return;
                }
                told = Some(now);
            }
            let moved = tokio::select! {
                moved = languages.changed() => moved,
                moved = away.changed() => moved,
            };
            if moved.is_err() {
                return;
            }
        }
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::SaysAway;
    use crate::runtime::kernel::tests::{awaited, own_network, view};

    #[test]
    fn a_view_hears_what_the_app_says_while_its_network_is_away_and_that_it_is_back() {
        let network = own_network();
        let says = |title: &'static str| -> SaysAway {
            std::sync::Arc::new(move |_| (Words::as_is(title), Words::as_is("Try again later.")))
        };
        let mut view = view();
        let nothing = wire::encode(&());
        assert!(answer(
            &mut view,
            Capability::Host,
            "network_away",
            1,
            &nothing,
            &None
        ));
        let mut hears = || match awaited(&mut view) {
            Some(wire::Event::Response {
                result: Ok(said),
                done: false,
                ..
            }) => wire::decode::<Option<NetworkAway>>(&said).unwrap(),
            other => panic!("no item: {other:?}"),
        };
        assert_eq!(hears(), None);
        for title in ["home-net doesn't answer", "home-net is blocked"] {
            network.says_it_is_away(Some(says(title)));
            let away = NetworkAway {
                title: title.into(),
                note: "Try again later.".into(),
            };
            assert_eq!(hears(), Some(away));
        }
        network.says_it_is_away(None);
        assert_eq!(hears(), None);
    }
}
