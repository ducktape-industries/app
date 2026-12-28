//! What the app wears of the network a view reads: its logo, and its words for the app's own sentences in a language the
//! app brings none for. Only the view that fills the network's profile role hands them over.

use super::node::spawn_host_subscription;
use super::*;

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

pub(super) fn words_wanted(view: &mut View, id: u64, payload: &[u8]) -> bool {
    if let Err(error) = wire::decode_asked::<()>(payload) {
        view.refuse(id, refusal::MALFORMED_REQUEST, error);
        return true;
    }
    let mut languages = crate::locale::follow();
    spawn_host_subscription(view, id, move |mut items| async move {
        let mut asked = None;
        loop {
            let wanted = Tongue::wanted(&languages.borrow_and_update()).to_vec();
            if asked.as_ref() != Some(&wanted) {
                let now = methods::WordsWanted {
                    languages: wanted.clone(),
                    of: ducktape_locale::OPEN_IN.map(str::to_owned).into(),
                    language: ducktape_locale::OWN_NAME.to_owned(),
                };
                if !items.send(Ok(wire::encode(&now))).await {
                    return;
                }
                asked = Some(wanted);
            }
            if languages.changed().await.is_err() {
                return;
            }
        }
    });
    true
}
