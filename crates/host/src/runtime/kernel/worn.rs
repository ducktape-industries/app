//! What the app wears of the network a view reads: its logo, and its words for the app's own sentences and for what the
//! network's views show in their manifests, in a language the app brings none for. Only the view that fills the network's
//! profile role hands them over.

use super::node::spawn_host_subscription;
use super::*;
use std::collections::BTreeSet;

fn is_the_networks(view: &mut View, id: u64) -> bool {
    let provider = view.connection.on.roster().mark_provider();
    let is_the_networks = provider == Some(view.program);
    if !is_the_networks {
        view.refuse(
            id,
            refusal::UNDECLARED_CAPABILITY,
            "Only the network’s profile role can supply what the app wears of it.",
        );
    }
    is_the_networks
}

fn handed<T: serde::de::DeserializeOwned>(view: &mut View, id: u64, payload: &[u8]) -> Option<T> {
    match wire::decode_asked(payload) {
        Ok(handed) => is_the_networks(view, id).then_some(handed),
        Err(error) => {
            view.refuse(id, refusal::MALFORMED_REQUEST, error);
            None
        }
    }
}

pub(super) fn mark(view: &mut View, id: u64, payload: &[u8]) -> bool {
    if let Some(picture) = handed(view, id, payload) {
        let connection = view.connection.rev;
        view.intents.push(Intent::NetworkMark {
            connection,
            picture,
        });
        view.done(id);
    }
    true
}

pub(super) fn words(view: &mut View, id: u64, payload: &[u8]) -> bool {
    if let Some(words) = handed(view, id, payload) {
        let connection = view.connection.rev;
        view.intents
            .push(Intent::NetworkWords { connection, words });
        view.done(id);
    }
    true
}

/// The app's own open sentences, and what the network's views show in their manifests where a reader may hear it from the
/// network at all.
fn wanting(languages: Vec<String>, packs: BTreeSet<String>) -> methods::WordsWanted {
    let own = ducktape_locale::OPEN_IN.map(str::to_owned).into_iter();
    let shown = packs.into_iter().filter(|_| !languages.is_empty());
    methods::WordsWanted {
        of: own.chain(shown).collect(),
        languages,
        language: ducktape_locale::OWN_NAME.to_owned(),
    }
}

pub(super) fn words_wanted(view: &mut View, id: u64, payload: &[u8]) -> bool {
    if let Err(error) = wire::decode_asked::<()>(payload) {
        view.refuse(id, refusal::MALFORMED_REQUEST, error);
        return true;
    }
    let on = view.connection.on.clone();
    let Some(mut read) = on.get().map(|network| network.faces.read()) else {
        view.refuse(id, refusal::NOT_CONNECTED, "on no network");
        return true;
    };
    let mut languages = crate::locale::follow();
    spawn_host_subscription(view, id, move |mut items| async move {
        let mut asked = None;
        loop {
            read.borrow_and_update();
            let Some(packs) = on.get().map(|network| network.faces.packs()) else {
                return;
            };
            let wanted = Tongue::wanted(&languages.borrow_and_update()).to_vec();
            let now = wanting(wanted, packs);
            if asked.as_ref() != Some(&now) {
                if !items.send(Ok(wire::encode(&now))).await {
                    return;
                }
                asked = Some(now);
            }
            let moved = tokio::select! {
                moved = languages.changed() => moved,
                moved = read.changed() => moved,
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

    #[test]
    fn a_network_is_asked_what_its_views_show_only_while_a_language_is_wanted_of_it() {
        let packs = BTreeSet::from(["chat-view/manifest".to_owned()]);
        let own = ducktape_locale::OPEN_IN.map(str::to_owned).to_vec();
        assert_eq!(wanting(Vec::new(), packs.clone()).of, own);
        let asked = wanting(vec!["ja".into()], packs);
        assert_eq!(asked.languages, ["ja"]);
        assert_eq!(asked.of, [own, vec!["chat-view/manifest".into()]].concat());
    }
}
