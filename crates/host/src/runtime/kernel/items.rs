//! `host.items` and `host.item`: the host asks a view which item a route of its program belongs to,
//! and the view answers. An ask the view leaves unanswered as its seat goes is answered with the
//! route itself.
use super::*;
use std::sync::atomic::AtomicU64;

fn next_ask() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed) + 1
}

impl View {
    pub(crate) fn ask_item(&mut self, route: String) -> super::super::ItemAsked {
        let Some(stream) = self.subscribers.first(Topic::Items) else {
            return super::super::ItemAsked::NoAsker;
        };
        let ask = next_ask();
        let asked = methods::ItemAsk {
            ask,
            route: route.clone(),
        };
        self.stream_item(stream, wire::encode(&asked));
        self.asked_items.insert(ask, route);
        super::super::ItemAsked::Asked(ask)
    }

    pub(crate) fn give_up_item_asks(&mut self) {
        for (ask, route) in std::mem::take(&mut self.asked_items) {
            self.intents.push(Intent::Item(ask, route));
        }
    }
}

pub(super) fn follow(view: &mut View, id: u64, payload: &[u8]) {
    if wire::decode_asked::<()>(payload).is_err() {
        view.refuse(
            id,
            refusal::MALFORMED_REQUEST,
            "items subscription takes no payload",
        );
        return;
    }
    view.subscribe(Topic::Items, id, None);
}

pub(super) fn answered(view: &mut View, id: u64, payload: &[u8]) {
    match methods::AnswerItem::decode_request(payload) {
        Ok(answer) => {
            let was_asked = view.asked_items.remove(&answer.ask).is_some();
            if was_asked {
                view.intents.push(Intent::Item(answer.ask, answer.item));
            }
            view.reply(id, Ok(methods::AnswerItem::encode_reply(&())));
        }
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::ItemAsked;

    fn asked_on(view: &View, stream: u64) -> Vec<String> {
        (view.pending.iter())
            .filter_map(|event| match event {
                wire::Event::Response {
                    id,
                    result: Ok(item),
                    ..
                } if *id == stream => wire::decode::<methods::ItemAsk>(item).ok(),
                _ => None,
            })
            .map(|ask| ask.route)
            .collect()
    }

    #[test]
    fn a_view_that_follows_no_item_asks_is_asked_nothing() {
        let mut view = crate::runtime::kernel::tests::view();
        assert_eq!(view.ask_item("general/4".into()), ItemAsked::NoAsker);
    }

    #[test]
    fn an_answer_comes_back_as_its_item_and_a_seat_gone_gives_each_route_back() {
        let mut view = crate::runtime::kernel::tests::view();
        follow(&mut view, 7, &[]);
        let ItemAsked::Asked(first) = view.ask_item("general/4".into()) else {
            panic!("the view follows host.items");
        };
        let ItemAsked::Asked(second) = view.ask_item("random/9".into()) else {
            panic!("the view follows host.items");
        };
        assert_eq!(asked_on(&view, 7), ["general/4", "random/9"]);
        let answer = methods::ItemIs {
            ask: first,
            item: "general".into(),
        };
        answered(&mut view, 8, &methods::AnswerItem::encode_request(&answer));
        view.give_up_item_asks();
        assert_eq!(
            view.intents,
            [
                Intent::Item(first, "general".into()),
                Intent::Item(second, "random/9".into())
            ]
        );
    }

    #[test]
    fn an_answer_to_no_open_ask_moves_nothing() {
        let mut view = crate::runtime::kernel::tests::view();
        follow(&mut view, 7, &[]);
        let answer = methods::ItemIs {
            ask: 999_999,
            item: "general".into(),
        };
        answered(&mut view, 8, &methods::AnswerItem::encode_request(&answer));
        assert!(view.intents.is_empty());
    }
}
