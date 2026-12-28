//! `host.card`, `host.card_lower` and `host.cards`: things of a view's own program on the device's lock
//! screen. A view names each by its link path; the device's cards are the shell's (`contract::Cards`),
//! and where it keeps none the three are requests this host does not know.
use super::node::{spawn_host_subscription, spawn_reply};
use super::*;
use crate::contract::{CardOf, CardRefused, Cards, os};

const NO_PRESS: &str = "`host.card` needs a press or key";
const NO_PATH: &str = "a card's path names nothing";

fn address(view: &View, path: &[String]) -> Option<String> {
    let path: Vec<&str> = path.iter().map(String::as_str).collect();
    ducklink::path(view.program, &path)
}

pub(super) fn raise(view: &mut View, id: u64, payload: &[u8]) -> bool {
    let Some(cards) = os().cards() else {
        return false;
    };
    let ask = match wire::decode_asked::<methods::CardAsk>(payload) {
        Ok(ask) => ask,
        Err(error) => {
            view.refuse(id, refusal::MALFORMED_REQUEST, error);
            return true;
        }
    };
    let Some(address) = address(view, &ask.path) else {
        view.refuse(id, refusal::MALFORMED_REQUEST, NO_PATH);
        return true;
    };
    if !view.take_activation() {
        view.refuse(id, refusal::NEEDS_GESTURE, NO_PRESS);
        return true;
    }
    let card = CardOf {
        chain: view.connection.chain.clone(),
        address,
        asks: [ask.query, ask.reply],
    };
    let tongue = view.tongue();
    let raised = cards.raise(card);
    spawn_reply(view, id, async move {
        raised.await.map_err(|refused| {
            let (code, why) = match refused {
                CardRefused::NotAllowed(why) => (refusal::CONSENT_REFUSED, why),
                CardRefused::Failed(why) => (refusal::HOST_FAULT, why),
            };
            wire::Error::new(code, why.said(tongue).to_string())
        })?;
        done()
    });
    true
}

pub(super) fn lower(view: &mut View, id: u64, payload: &[u8]) -> bool {
    let Some(cards) = os().cards() else {
        return false;
    };
    match wire::decode_asked::<Vec<String>>(payload) {
        Ok(path) => {
            if let Some(address) = address(view, &path) {
                cards.lower(&view.connection.chain, &address);
            }
            view.done(id);
        }
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
    true
}

fn up(cards: &dyn Cards, chain: &str, program: &str) -> Vec<Vec<String>> {
    let up = cards.up(chain).into_iter();
    up.filter_map(|address| ducklink::parts(&address))
        .filter(|(of, _)| of == program)
        .map(|(_, path)| path)
        .collect()
}

pub(super) fn follow(view: &mut View, id: u64, payload: &[u8]) -> bool {
    let Some(cards) = os().cards() else {
        return false;
    };
    if let Err(error) = wire::decode_asked::<()>(payload) {
        view.refuse(id, refusal::MALFORMED_REQUEST, error);
        return true;
    }
    let (chain, program) = (view.connection.chain.clone(), view.program);
    spawn_host_subscription(view, id, move |mut items| async move {
        let mut moved = cards.moved();
        loop {
            moved.mark_unchanged();
            let now = wire::encode(&up(cards, &chain, program));
            if !items.send(Ok(now)).await {
                return;
            }
            if moved.changed().await.is_err() {
                return;
            }
        }
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::testing::TestCards;
    use crate::runtime::kernel::tests::{awaited, outcome, refusal_code, view};
    use crate::runtime::view::Press;

    fn asked(view: &mut View, id: u64, kind: &str, payload: Vec<u8>) {
        let kind = kind.into();
        view.answer(wire::Request { id, kind, payload }, &None);
    }

    fn ask(path: &[&str]) -> Vec<u8> {
        wire::encode(&methods::CardAsk {
            path: path.iter().map(|part| (*part).to_owned()).collect(),
            query: 33,
            reply: 25,
        })
    }

    #[test]
    fn a_device_with_no_cards_knows_none_of_their_methods() {
        let mut view = view();
        for (id, kind, payload) in [
            (1, "host.card", ask(&["7"])),
            (2, "host.card_lower", wire::encode(&vec!["7".to_owned()])),
            (3, "host.cards", Vec::new()),
        ] {
            view.activation = Some(Press::now());
            asked(&mut view, id, kind, payload);
            let refused = refusal_code(&mut view);
            assert_eq!(refused.as_deref(), Some(refusal::UNKNOWN_REQUEST), "{kind}");
        }
        assert!(!hosted::hosted(Default::default()).contains(&"host.cards".to_owned()));
    }

    #[test]
    fn a_press_puts_up_a_card_of_the_view_s_own_thing_and_the_view_hears_which_are_up() {
        let cards = TestCards::kept();
        assert!(hosted::hosted(Default::default()).contains(&"host.cards".to_owned()));
        let mut view = view();
        let (chain, program) = (view.connection.chain.clone(), view.program);
        asked(&mut view, 1, "host.card", ask(&["call", "7"]));
        assert_eq!(refusal_code(&mut view).as_deref(), Some("needs_gesture"));
        let heard = |view: &mut View| match awaited(view) {
            Some(wire::Event::Response { id: 2, result, .. }) => {
                wire::decode::<Vec<Vec<String>>>(&result.unwrap()).unwrap()
            }
            other => panic!("{other:?}"),
        };
        asked(&mut view, 2, "host.cards", Vec::new());
        assert!(heard(&mut view).is_empty());

        for path in [&["call", "7"][..], &["call", "8"][..]] {
            view.activation = Some(Press::now());
            asked(&mut view, 3, "host.card", ask(path));
        }
        let of = |path: &[&str]| CardOf {
            chain: chain.clone(),
            address: ducklink::path(program, path).unwrap(),
            asks: [33, 25],
        };
        let mut elsewhere = of(&["call", "9"]);
        elsewhere.address = ducklink::path("org/other", &["9"]).unwrap();
        let up = std::mem::take(&mut *cards.up.lock().unwrap());
        assert_eq!(up, [of(&["call", "7"]), of(&["call", "8"])]);
        *cards.up.lock().unwrap() = [up, vec![elsewhere]].concat();

        let mut ends = view_of(program);
        asked(&mut ends, 2, "host.cards", Vec::new());
        assert_eq!(heard(&mut ends), [["call", "7"], ["call", "8"]]);
        let path = wire::encode(&vec!["call".to_owned(), "7".to_owned()]);
        asked(&mut ends, 4, "host.card_lower", path);
        assert_eq!(refusal_code(&mut ends), None);
        assert_eq!(heard(&mut ends), [["call", "8"]]);
    }

    fn view_of(program: &'static str) -> View {
        let mut view = view();
        view.program = program;
        view
    }

    #[test]
    fn a_card_that_is_not_put_up_is_refused_by_whose_word_it_was() {
        let cards = TestCards::kept();
        let mut view = view();
        let why = || ducktape_locale::Phrase::as_is("no");
        for (refused, code) in [
            (CardRefused::NotAllowed(why()), refusal::CONSENT_REFUSED),
            (CardRefused::Failed(why()), refusal::HOST_FAULT),
        ] {
            *cards.refuses.lock().unwrap() = Some(refused);
            view.activation = Some(Press::now());
            asked(&mut view, 5, "host.card", ask(&["7"]));
            assert_eq!(outcome(&mut view), (5, Some(code.to_owned())));
        }
        asked(&mut view, 6, "host.card", ask(&[""]));
        let malformed = refusal_code(&mut view);
        assert_eq!(malformed.as_deref(), Some(refusal::MALFORMED_REQUEST));
    }
}
